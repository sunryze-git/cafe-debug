//! JSON-RPC and the MCP methods
use serde_json::{Value, json};

use crate::console::Call;
use crate::tools;

/// Newest first
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "Controls one real Wii U on the network: see its screens, press its GamePad, start and leave programs, and read crashes, logs, memory and files.

- Start with console_status. It never fails: it says what is running, whether the console crashed or cannot be reached, and what to do next.
- To use a program, take a screenshot, send one input, and look again. The input tools can return the screenshot themselves (`screenshot`). In a gamepad screenshot, pixels are touch positions.
- To change program, use list_titles with start_title, start_sd_program for homebrew on the SD card, launch_program for a build on this PC, or go_to_menu. They wait for the load and return once the new program draws. A game then often shows logos for a while: look with screenshot, which can wait first. The HOME Menu cannot be opened.
- After a crash only crash_report, screenshot, the memory, SD card and hardware tools and restart_console work, until the console has restarted.
- The console has one owner: other people and agents may be using it. Starting a program or restarting ends the running one without saving.";

pub fn result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

pub fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The ID of the request a client gives up on
pub fn cancelled_request(message: &Value) -> Option<&Value> {
    (message["method"] == "notifications/cancelled")
        .then(|| message["params"].get("requestId"))
        .flatten()
}

/// None for a notification
pub fn handle(request: &Value, server: &tools::Server, call: &Call) -> Option<Value> {
    let invalid = |id: Option<Value>, message| Some(error(id.unwrap_or_default(), -32600, message));
    if !request.is_object() {
        return invalid(None, "request must be an object");
    }

    let id = request.get("id").cloned();
    if let Some(id) = &id
        && !(id.is_string() || id.is_number() || id.is_null())
    {
        return invalid(None, "id must be a string, number, or null");
    }

    if request["jsonrpc"] != "2.0" {
        return invalid(id, "jsonrpc must be 2.0");
    }

    let Some(method) = request["method"].as_str() else {
        return invalid(id, "request must contain a method");
    };

    let Some(id) = id else {
        // Nothing here acts on a notification, and none is ever answered
        return None;
    };

    let empty = json!({});
    let params = request.get("params").unwrap_or(&empty);
    if !params.is_object() {
        return Some(error(id, -32602, "params must be an object"));
    }

    Some(match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|version| **version == asked);
            result(
                id,
                json!({
                    "protocolVersion": version.unwrap_or(&VERSIONS[0]),
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "cafe-debug", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": INSTRUCTIONS
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => result(id, json!({"tools": server.list()})),
        "tools/call" => match params["name"].as_str() {
            None => error(id, -32602, "tools/call requires a string name"),
            Some(name) => match server.call(name, params.get("arguments"), call) {
                None => error(id, -32602, &format!("unknown tool: {name}")),
                Some(content) => result(id, content),
            },
        },
        _ if method.starts_with("notifications/") => {
            error(id, -32600, "notification must not have an id")
        }
        _ => error(id, -32601, "method not found"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(request: Value) -> Option<Value> {
        handle(&request, &tools::Server::new(None), &Call::default())
    }

    fn code(request: Value) -> i64 {
        answer(request).unwrap()["error"]["code"].as_i64().unwrap()
    }

    #[test]
    fn initialize_agrees_on_a_version() {
        for (asked, agreed) in [
            ("2024-11-05", "2024-11-05"),
            ("2025-06-18", "2025-06-18"),
            ("2099-01-01", VERSIONS[0]),
        ] {
            let request = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": asked}});
            let result = &answer(request).unwrap()["result"];
            assert_eq!(result["protocolVersion"], agreed);
            assert_eq!(result["serverInfo"]["name"], "cafe-debug");
        }
    }

    #[test]
    fn the_instructions_name_tools_that_exist() {
        let server = tools::Server::new(None);
        let listed = server.list();
        let names: Vec<_> = listed
            .iter()
            .filter_map(|tool| tool["name"].as_str())
            .collect();
        for word in INSTRUCTIONS.split(|c: char| !c.is_ascii_lowercase() && c != '_') {
            assert!(!word.contains('_') || names.contains(&word), "{word}");
        }
    }

    #[test]
    fn malformed_requests_are_refused_and_notifications_ignored() {
        assert_eq!(code(json!(null)), -32600);
        assert_eq!(
            code(json!({"jsonrpc": "1.0", "id": 1, "method": "ping"})),
            -32600
        );
        assert_eq!(
            code(json!({"jsonrpc": "2.0", "id": {}, "method": "ping"})),
            -32600
        );
        assert_eq!(code(json!({"jsonrpc": "2.0", "id": 1})), -32600);
        assert_eq!(
            code(json!({"jsonrpc": "2.0", "id": "x", "method": "missing"})),
            -32601
        );
        let method =
            |method, params| json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        assert_eq!(code(method("tools/call", json!([]))), -32602);
        assert_eq!(
            code(method("tools/call", json!({"name": "power_off"}))),
            -32602
        );
        assert_eq!(code(method("notifications/initialized", json!({}))), -32600);

        let notification = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(answer(notification).is_none());
    }

    #[test]
    fn only_a_cancellation_names_a_request() {
        let params = json!({"requestId": 7});
        let cancel = json!({"method": "notifications/cancelled", "params": params});
        assert_eq!(cancelled_request(&cancel), Some(&json!(7)));
        assert_eq!(
            cancelled_request(&json!({"method": "ping", "params": params})),
            None
        );
        assert_eq!(cancelled_request(&json!([])), None);
    }
}
