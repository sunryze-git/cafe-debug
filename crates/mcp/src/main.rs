//! An MCP server over stdio for one Wii U (`docs/mcp.md`)
mod agent;
mod console;
mod log_buffer;
mod programs;
mod remote_control;
mod rpc;
mod schema;
mod tools;

use std::io::{self, BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use console::{Call, lock};

const MAX_LINE: usize = 1 << 20;
/// How long calls may still run once the client has closed the input
const CLOSING_TIMEOUT: Duration = Duration::from_secs(30);
const IDLE_CHECK: Duration = Duration::from_secs(30);

fn main() {
    let server = Arc::new(tools::Server::new(None));
    let idle = server.clone();
    thread::spawn(move || {
        loop {
            thread::sleep(IDLE_CHECK);
            idle.release_idle();
        }
    });
    serve(io::stdin().lock(), io::stdout(), server);
}

struct Running {
    id: Value,
    call: Arc<Call>,
}

/// Answers each request on its own thread, so that a long tool does not hold up the others
fn serve(input: impl io::Read, output: impl Write + Send + 'static, server: Arc<tools::Server>) {
    let output = Arc::new(Mutex::new(output));
    let running = Arc::new(Mutex::new(Vec::<Running>::new()));
    let mut input = BufReader::new(input);

    loop {
        let line = match read_line_bounded(&mut input) {
            Ok(Some(line)) if line.trim_ascii().is_empty() => continue,
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(LineReadError::TooLong) => {
                let reply = rpc::error(Value::Null, -32700, "input line exceeds 1 MiB");
                send(&output, &reply);
                continue;
            }
            Err(LineReadError::Io(error)) => {
                eprintln!("cafe-debug-mcp: stdin: {error}");
                break;
            }
        };

        let request = match serde_json::from_slice::<Value>(&line) {
            Ok(request) => request,
            Err(error) => {
                let message = format!("invalid JSON: {error}");
                send(&output, &rpc::error(Value::Null, -32700, &message));
                continue;
            }
        };

        let is_batch = request.is_array();
        let requests = match request {
            Value::Array(batch) => batch,
            request => vec![request],
        };
        if requests.is_empty() {
            let reply = rpc::error(Value::Null, -32600, "empty batch is invalid");
            send(&output, &reply);
            continue;
        }

        let mut calls = Vec::new();
        for request in requests {
            if let Some(id) = rpc::cancelled_request(&request) {
                if let Some(entry) = lock(&running).iter().find(|entry| entry.id == *id) {
                    entry.call.cancel();
                }
                continue;
            }
            let call = Arc::new(Call::default());
            server.queue(&request, &call);
            lock(&running).push(Running {
                id: request.get("id").cloned().unwrap_or_default(),
                call: call.clone(),
            });
            calls.push((request, call));
        }

        let (output, running, server) = (output.clone(), running.clone(), server.clone());
        thread::spawn(move || {
            let mut replies = Vec::new();
            for (request, call) in &calls {
                let reply = rpc::handle(request, &server, call);
                server.leave_queue(call);
                // A cancelled request is not answered
                replies.extend(reply.filter(|_| !call.is_cancelled()));
            }
            if is_batch && !replies.is_empty() {
                send(&output, &Value::Array(replies));
            } else if let Some(reply) = replies.pop() {
                send(&output, &reply);
            }
            lock(&running)
                .retain(|entry| !calls.iter().any(|(_, call)| Arc::ptr_eq(&entry.call, call)));
        });
    }

    let end = Instant::now() + CLOSING_TIMEOUT;
    while !lock(&running).is_empty() && Instant::now() < end {
        thread::sleep(Duration::from_millis(5));
    }
}

fn send(output: &Mutex<impl Write>, reply: &Value) {
    let mut output = lock(output);
    if writeln!(output, "{reply}")
        .and_then(|()| output.flush())
        .is_err()
    {
        // The client is gone, and nothing else reads the answers
        std::process::exit(1);
    }
}

#[derive(Debug)]
enum LineReadError {
    TooLong,
    Io(io::Error),
}

fn read_line_bounded(input: &mut impl BufRead) -> Result<Option<Vec<u8>>, LineReadError> {
    let mut line = Vec::new();
    let mut oversized = false;

    loop {
        let available = input.fill_buf().map_err(LineReadError::Io)?;
        if available.is_empty() {
            return if line.is_empty() && !oversized {
                Ok(None)
            } else if oversized {
                Err(LineReadError::TooLong)
            } else {
                Ok(Some(line))
            };
        }

        let length = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |index| index + 1);
        if !oversized {
            if line.len() + length > MAX_LINE {
                oversized = true;
                line.clear();
            } else {
                line.extend_from_slice(&available[..length]);
            }
        }

        let finished = available[length - 1] == b'\n';
        input.consume(length);

        if finished {
            return if oversized {
                Err(LineReadError::TooLong)
            } else {
                Ok(Some(line))
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use serde_json::json;

    use super::*;

    #[test]
    fn line_reader_caps_input_and_recovers_at_next_line() {
        let mut data = vec![b'x'; MAX_LINE + 1];
        data.extend_from_slice(b"\n{}\n");
        let mut reader = BufReader::new(data.as_slice());

        assert!(matches!(
            read_line_bounded(&mut reader),
            Err(LineReadError::TooLong)
        ));
        assert_eq!(
            read_line_bounded(&mut reader).unwrap(),
            Some(b"{}\n".to_vec())
        );
        assert_eq!(read_line_bounded(&mut reader).unwrap(), None);
    }

    struct Lines(mpsc::Sender<Value>, Vec<u8>);

    impl Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.1.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            let reply = serde_json::from_slice(&std::mem::take(&mut self.1))?;
            self.0.send(reply).map_err(io::Error::other)
        }
    }

    #[test]
    fn a_slow_tool_holds_up_nothing_and_can_be_cancelled() {
        // An agent that accepts and never answers
        let silent = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let host = silent.local_addr().unwrap().to_string();
        let server = Arc::new(tools::Server::new(Some(console::Console::new(&host))));
        let (reader, mut writer) = io::pipe().unwrap();
        let (sender, replies) = mpsc::channel();
        let serving = thread::spawn(move || serve(reader, Lines(sender, Vec::new()), server));
        let next = || replies.recv_timeout(Duration::from_secs(4)).unwrap();

        let start = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "crash_report", "arguments": {}}});
        writeln!(writer, "{start}\n\nnot json").unwrap();
        assert_eq!(next()["error"]["code"], -32700);
        writeln!(
            writer,
            "{}",
            json!({"jsonrpc": "2.0", "id": 2, "method": "ping"})
        )
        .unwrap();
        assert_eq!(next()["id"], 2);

        // Each call of a batch can be cancelled by itself
        writeln!(writer, "[]").unwrap();
        assert_eq!(next()["error"]["code"], -32600);
        let mut slow = start.clone();
        slow["id"] = json!(3);
        let batch = json!([slow, {"jsonrpc": "2.0", "id": 4, "method": "ping"}]);
        let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": 3}});
        writeln!(writer, "{batch}\n{cancel}").unwrap();
        let replies_to_batch = next();
        assert_eq!(replies_to_batch.as_array().unwrap().len(), 1);
        assert_eq!(replies_to_batch[0]["id"], 4);

        let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
            "params": {"requestId": 1}});
        writeln!(writer, "{cancel}").unwrap();
        drop(writer);
        serving.join().unwrap();
        assert!(replies.recv().is_err(), "the cancelled call was answered");
    }
}
