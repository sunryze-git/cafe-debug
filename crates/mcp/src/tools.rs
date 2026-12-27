//! The list of tools and what runs each
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::console::{Call, Console, lock};
use crate::{agent, programs, remote_control, schema};

/// What a tool did, and an image when it has one
pub struct Output {
    pub details: Value,
    pub png: Option<Vec<u8>>,
}

impl From<Value> for Output {
    fn from(details: Value) -> Output {
        Output { details, png: None }
    }
}

pub type Run = fn(&Console, &Call, &Value) -> Result<Output, String>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Reads,
    /// Changes something that ends by itself or can be put back
    Changes,
    /// Can lose what the running program has not saved
    Disrupts,
}

pub struct Tool {
    pub name: &'static str,
    pub description: String,
    pub effect: Effect,
    /// Acts on the running program, so calls run one after the other as they came in
    pub in_order: bool,
    pub schema: Value,
    pub run: Run,
}

/// An input schema
pub fn arguments(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

pub struct Server {
    tools: Vec<Tool>,
    console: Result<Console, String>,
    in_order: Mutex<VecDeque<Arc<Call>>>,
}

impl Server {
    /// The console the environment names, unless one is given
    pub fn new(console: Option<Console>) -> Server {
        Server {
            tools: [agent::tools(), programs::tools(), remote_control::tools()]
                .into_iter()
                .flatten()
                .collect(),
            console: console.map_or_else(Console::from_environment, Ok),
            in_order: Mutex::default(),
        }
    }

    pub fn list(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": tool.schema,
                    "annotations": {
                        "readOnlyHint": tool.effect == Effect::Reads,
                        "destructiveHint": tool.effect == Effect::Disrupts,
                        "openWorldHint": false
                    }
                })
            })
            .collect()
    }

    fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|tool| tool.name == name)
    }

    /// Takes the call's place in the order the requests arrive
    pub fn queue(&self, request: &Value, call: &Arc<Call>) {
        let name = request["params"]["name"].as_str().unwrap_or_default();
        if request["method"] == "tools/call" && self.tool(name).is_some_and(|tool| tool.in_order) {
            lock(&self.in_order).push_back(call.clone());
        }
    }

    pub fn leave_queue(&self, call: &Arc<Call>) {
        lock(&self.in_order).retain(|queued| !Arc::ptr_eq(queued, call));
    }

    pub fn release_idle(&self) {
        if let Ok(console) = &self.console {
            programs::release_idle_logs(console);
        }
    }

    fn wait_in_queue(&self, call: &Call) -> Result<(), String> {
        let must_wait = || {
            let queue = lock(&self.in_order);
            let place = queue
                .iter()
                .position(|queued| std::ptr::eq(&**queued, call));
            queue
                .iter()
                .take(place.unwrap_or(0))
                .any(|earlier| !earlier.lets_others_go.load(Ordering::Acquire))
        };
        while must_wait() {
            call.sleep(Duration::from_millis(5))?;
        }
        call.check()
    }

    /// The result of a tool, also for a tool that failed, or None when there is no such tool
    pub fn call(&self, name: &str, arguments: Option<&Value>, call: &Call) -> Option<Value> {
        let tool = self.tool(name)?;
        let empty = json!({});
        let arguments = arguments.unwrap_or(&empty);
        let run = || {
            schema::check(&tool.schema, arguments, name)?;
            self.wait_in_queue(call)?;
            (tool.run)(
                self.console.as_ref().map_err(String::clone)?,
                call,
                arguments,
            )
        };
        Some(match run() {
            Ok(Output { details, png }) => {
                let mut content = Vec::new();
                if let Some(png) = png {
                    content.push(json!({"type": "image", "data": STANDARD.encode(png), "mimeType": "image/png"}));
                }
                content.push(json!({"type": "text", "text": details.to_string()}));
                json!({"content": content, "structuredContent": details})
            }
            Err(error) => {
                json!({"content": [{"type": "text", "text": error}], "isError": true})
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tool's error text, without a console to connect to
    pub fn refusal(name: &str, arguments: Value) -> String {
        let server = Server::new(Some(Console::new("127.0.0.1:1")));
        let result = server
            .call(name, Some(&arguments), &Call::default())
            .unwrap();
        assert_eq!(result["isError"], true, "{name} {arguments}");
        result["content"][0]["text"].as_str().unwrap().to_owned()
    }

    #[test]
    fn every_tool_is_described_and_takes_only_what_it_lists() {
        let server = Server::new(None);
        for tool in &server.tools {
            assert!(tool.description.len() > 40, "{}", tool.name);
            assert_eq!(tool.schema["additionalProperties"], false);
            for name in tool.schema["required"].as_array().unwrap() {
                assert!(!tool.schema["properties"][name.as_str().unwrap()].is_null());
            }
            assert!(refusal(tool.name, json!({"unexpected": 1})).contains("unexpected"));
        }
    }

    #[test]
    fn no_tool_turns_the_console_off_or_writes_to_it() {
        let server = Server::new(None);
        for name in ["power_off", "write_memory", "upload_sd_file"] {
            assert!(server.call(name, None, &Call::default()).is_none());
        }
        let disrupting: Vec<_> = server
            .tools
            .iter()
            .filter(|tool| tool.effect == Effect::Disrupts)
            .map(|tool| tool.name)
            .collect();
        for name in [
            "restart_console",
            "start_title",
            "go_to_menu",
            "press_buttons",
        ] {
            assert!(disrupting.contains(&name), "{name}");
        }
    }

    #[test]
    fn calls_on_the_program_keep_their_order() {
        let server = Arc::new(Server::new(None));
        let request = |name| json!({"method": "tools/call", "params": {"name": name}});
        let calls: Vec<_> = (0..3).map(|_| Arc::new(Call::default())).collect();
        server.queue(&request("press_buttons"), &calls[0]);
        server.queue(&request("console_status"), &calls[1]);
        server.queue(&request("screenshot"), &calls[2]);

        assert_eq!(server.wait_in_queue(&calls[0]), Ok(()));
        assert_eq!(server.wait_in_queue(&calls[1]), Ok(()), "it is not queued");
        let (waiting, last) = (server.clone(), calls[2].clone());
        let thread = std::thread::spawn(move || waiting.wait_in_queue(&last));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!thread.is_finished());
        server.leave_queue(&calls[0]);
        assert_eq!(thread.join().unwrap(), Ok(()));

        // A run lets the others go once its upload is complete
        let (run, input) = (Arc::new(Call::default()), Arc::new(Call::default()));
        server.leave_queue(&calls[2]);
        server.queue(&request("run_program"), &run);
        server.queue(&request("press_buttons"), &input);
        let (waiting, last) = (server.clone(), input.clone());
        let thread = std::thread::spawn(move || waiting.wait_in_queue(&last));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!thread.is_finished());
        run.lets_others_go.store(true, Ordering::Release);
        assert_eq!(thread.join().unwrap(), Ok(()));
    }
}
