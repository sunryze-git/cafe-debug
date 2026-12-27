mod remote_control;

use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use logs::Ports;
use runner::{RunControl, RunOptions};

use remote_control::{buttons_schema, duration_schema, input_annotations, position_schema};

use protocol::{Client, MAX_READ, ReadMethod, SdList, SdRead};
use serde_json::{Value, json};

const MCP_VERSION: &str = "2024-11-05";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_LINE: usize = 1 << 20;
const MAX_MEMORY_READ: u32 = 1 << 14;
const MAX_SD_DOWNLOAD: u32 = 128 << 20;
const SD_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

fn main() {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut output = stdout.lock();
    let mut input = BufReader::new(stdin.lock());

    loop {
        let line = match read_line_bounded(&mut input) {
            Ok(Some(line)) => line,
            Ok(None) => break,
            Err(LineReadError::TooLong) => {
                let response = rpc_error(Value::Null, -32700, "input line exceeds 1 MiB");
                if writeln!(output, "{response}").is_err() {
                    break;
                }

                let _ = output.flush();
                continue;
            }
            Err(LineReadError::Io(error)) => {
                eprintln!("cafe-debug-mcp: stdin: {error}");
                break;
            }
        };

        let response = match serde_json::from_slice::<Value>(&line) {
            Ok(request) => handle(request),
            Err(error) => Some(rpc_error(
                Value::Null,
                -32700,
                &format!("invalid JSON: {error}"),
            )),
        };

        if let Some(response) = response
            && writeln!(output, "{response}").is_err()
        {
            break;
        }

        if output.flush().is_err() {
            break;
        }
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

fn handle(request: Value) -> Option<Value> {
    if let Value::Array(batch) = request {
        if batch.is_empty() {
            return Some(rpc_error(Value::Null, -32600, "empty batch is invalid"));
        }

        let replies: Vec<_> = batch.into_iter().filter_map(handle_one).collect();
        return (!replies.is_empty()).then_some(Value::Array(replies));
    }

    handle_one(request)
}

fn handle_one(request: Value) -> Option<Value> {
    if !request.is_object() {
        return Some(rpc_error(Value::Null, -32600, "request must be an object"));
    }

    let id = request.get("id").cloned();
    if let Some(id) = &id
        && !(id.is_string() || id.is_number() || id.is_null())
    {
        return Some(rpc_error(
            Value::Null,
            -32600,
            "id must be a string, number, or null",
        ));
    }

    if request.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(rpc_error(
            id.unwrap_or(Value::Null),
            -32600,
            "jsonrpc must be 2.0",
        ));
    }

    let Some(method) = request.get("method").and_then(Value::as_str) else {
        return Some(rpc_error(
            id.unwrap_or(Value::Null),
            -32600,
            "request must contain a method",
        ));
    };

    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));
    if !params.is_object() {
        return id.map(|id| rpc_error(id, -32602, "params must be an object"));
    }

    match method {
        "notifications/initialized" | "notifications/cancelled" => {
            if id.is_some() {
                id.map(|id| rpc_error(id, -32600, "notification must not have an id"))
            } else {
                None
            }
        }
        "initialize" => id.map(|id| {
            rpc_result(
                id,
                json!({
                    "protocolVersion": MCP_VERSION,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "cafe-debug", "version": env!("CARGO_PKG_VERSION")}
                }),
            )
        }),
        "ping" => id.map(|id| rpc_result(id, json!({}))),
        "tools/list" => id.map(|id| rpc_result(id, json!({"tools": tools()}))),
        "tools/call" => id.map(|id| {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return rpc_error(id, -32602, "tools/call requires a string name");
            };

            let arguments = match params.get("arguments") {
                Some(Value::Object(arguments)) => Value::Object(arguments.clone()),
                Some(_) => return rpc_error(id, -32602, "arguments must be an object"),
                None => json!({}),
            };

            if name == "screenshot" {
                return match remote_control::screenshot(&arguments) {
                    Ok(result) => rpc_result(id, result),
                    Err(error) => tool_error(id, &error),
                };
            }

            match call_tool(name, &arguments) {
                Ok(result) => rpc_result(
                    id,
                    json!({
                        "content": [{"type": "text", "text": result.to_string()}],
                        "structuredContent": result
                    }),
                ),
                Err(error) => tool_error(id, &error),
            }
        }),
        _ => id.map(|id| rpc_error(id, -32601, "method not found")),
    }
}

fn rpc_result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn tool_error(id: Value, error: &str) -> Value {
    rpc_result(
        id,
        json!({"content": [{"type": "text", "text": error}], "isError": true}),
    )
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn tools() -> Value {
    json!([
        {
            "name": "console_info",
            "description": "Read the connected Wii U agent name, protocol version, and crash count.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "crash_report",
            "description": "Read the most recent crash report from the agent.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "memory_regions",
            "description": "List the agent's permitted IOSU memory ranges. Addresses are IOSU addresses, not Cafe OS effective addresses.",
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "read_memory",
            "description": "Read up to 16384 bytes from one agent-permitted IOSU memory range. Check memory_regions first. Inaccessible mappings can panic IOSU.",
            "inputSchema": {"type": "object", "properties": {
                "address": {"type": "string", "minLength": 1, "maxLength": 10, "description": "IOSU address in decimal or 0x-prefixed hexadecimal"},
                "length": {"type": "integer", "minimum": 0, "maximum": 16384}
            }, "required": ["address", "length"], "additionalProperties": false}
        },
        {
            "name": "run_program",
            "description": "Upload one local .rpx or .wuhb to the selected Wii U, capture logs, and wait for a literal program log marker and crash-free settle period. Requires a new output directory. Does not restart the console.",
            "inputSchema": {"type": "object", "properties": {
                "program": {"type": "string", "minLength": 1, "description": "Local path to a .rpx or .wuhb"},
                "until": {"type": "string", "minLength": 1, "description": "Nonempty literal program log text emitted by the program"},
                "out": {"type": "string", "minLength": 1, "description": "New local directory for logs and result files"},
                "timeout_seconds": {"type": "number", "exclusiveMinimum": 0, "maximum": 600},
                "settle_seconds": {"type": "number", "minimum": 0, "maximum": 599}
            }, "required": ["program", "until", "out"], "additionalProperties": false}
        },
        {
            "name": "list_sd",
            "description": "Read one page of Wii U SD entries. Use canonical absolute paths under /vol/external01 and pass next_offset to continue.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string", "minLength": 15, "maxLength": 255, "pattern": "^/vol/external01(?:/(?!\\.{1,2}(?:/|$))[^/\\\\]+)*$"},
                "offset": {"type": "integer", "minimum": 0, "maximum": 4294967295u64}
            }, "required": ["path"], "additionalProperties": false}
        },
        {
            "name": "download_sd_file",
            "description": "Download a Wii U SD file to a new local file. Reads at most max_bytes (capped at 128 MiB), verifies file size remains stable, and never overwrites an existing local path.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string", "minLength": 17, "maxLength": 255, "pattern": "^/vol/external01/(?!\\.{1,2}(?:/|$))[^/\\\\]+(?:/(?!\\.{1,2}(?:/|$))[^/\\\\]+)*$"},
                "local_path": {"type": "string", "minLength": 1, "maxLength": 4096},
                "max_bytes": {"type": "integer", "minimum": 0, "maximum": 134217728}
            }, "required": ["path", "local_path", "max_bytes"], "additionalProperties": false}
        },
        {
            "name": "launch_program",
            "description": "Upload a local .rpx or .wuhb to the selected Wii U with WIILOAD. Upload completion does not acknowledge that the program executed. Use run_program when a program log marker and crash-free settle window are needed.",
            "inputSchema": {"type": "object", "properties": {
                "program": {"type": "string", "minLength": 1, "description": "Local path to a .rpx or .wuhb"},
                "timeout_seconds": {"type": "number", "exclusiveMinimum": 0, "maximum": 600}
            }, "required": ["program"], "additionalProperties": false}
        },
        {
            "name": "bsp_catalog",
            "description": "List the raw identifier, canonical name, entity path, and byte size for the supported IOS-BSP attributes. No live query is made.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "bsp_read",
            "description": "Read one supported IOS-BSP attribute and return its raw bytes as hex. Values are not decoded or assigned units. system_clock is the raw Sys/ClockInfo result, not an Espresso CPU or GPU frequency. fan_mode is a GPIO fast/slow control state, not measured fan RPM. No temperature reading is exposed.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {"type": "object", "properties": {
                "attribute": {"type": "string", "enum": ["board_revision", "asic_revision", "device_presence", "power_mode", "iop_clock", "cpu_util", "smc_revision", "notification_led", "rtc_revision", "rtc_counter", "rtc_low_battery", "ppc_summary", "ppc_core0_properties", "ppc_core1_properties", "ppc_core2_properties", "os_version", "system_clock", "fan_mode", "fan_power", "power_failure_state", "rtc_sram", "system_error", "drh_reset_support", "wake_timer", "wake_timer_enabled", "woke_by_timer", "off_timer", "off_timer_enabled", "ddr_counters"]}
            }, "required": ["attribute"], "additionalProperties": false}
        },
        {
            "name": "bsp_pulse_led",
            "description": "Physically changes the Wii U notification LED, then restores the value captured before the change when the duration ends or on bsp_restore_led. Give either a named color or a raw value: bits 0x20 blue, 0x10 blue blink, 0x08 red, 0x04 red blink, 0x02 orange, 0x01 orange blink (wiiubrew layout, not verified on hardware). duration_ms 0 holds until restored. Agents built before hold support accept only blue, red and purple for 100 to 5000 ms. It does not reset or power-cycle the console.",
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": true},
            "inputSchema": {"type": "object", "properties": {
                "color": {"type": "string", "enum": ["blue", "red", "purple", "orange"]},
                "value": {"type": "integer", "minimum": 0, "maximum": 63},
                "duration_ms": {"type": "integer", "minimum": 0, "maximum": 5000, "default": 1000, "description": "0 holds until bsp_restore_led; otherwise 100 to 5000"}
            }, "additionalProperties": false}
        },
        {
            "name": "bsp_restore_led",
            "description": "End the queued or active LED change with this ticket early and write back the value captured before it. Needs an agent with hold support.",
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": true},
            "inputSchema": {"type": "object", "properties": {
                "ticket": {"type": "integer", "minimum": 1, "maximum": 4294967295u64}
            }, "required": ["ticket"], "additionalProperties": false}
        },
        {
            "name": "bsp_led_status",
            "description": "Read the queued or active LED preview ticket and restoration status.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false}
        },
        {
            "name": "screenshot",
            "description": "See what the running Wii U program shows on the TV or the GamePad: its next finished frame, as an image. Needs the remote-control Aroma plugin. A TV image wider than 1280 pixels is returned at half size; save_to always gets the full size. The HOME Menu and crash screens cannot be captured.",
            "annotations": {"readOnlyHint": true},
            "inputSchema": {"type": "object", "properties": {
                "screen": {"type": "string", "enum": ["tv", "gamepad"]},
                "save_to": {"type": "string", "minLength": 1, "maxLength": 4096, "description": "New local PNG file; an existing one is not overwritten"}
            }, "required": ["screen"], "additionalProperties": false}
        },
        {
            "name": "press_buttons",
            "description": "Hold GamePad buttons together, then release them. Returns once the program has read them. The result counts the GamePad samples that had the input. Needs the remote-control Aroma plugin.",
            "annotations": input_annotations(),
            "inputSchema": {"type": "object", "properties": {
                "buttons": buttons_schema(),
                "duration_ms": duration_schema()
            }, "required": ["buttons"], "additionalProperties": false}
        },
        {
            "name": "move_stick",
            "description": "Hold one GamePad stick in a position, then let go. Needs the remote-control Aroma plugin.",
            "annotations": input_annotations(),
            "inputSchema": {"type": "object", "properties": {
                "stick": {"type": "string", "enum": ["left", "right"]},
                "x": {"type": "number", "minimum": -1, "maximum": 1, "description": "Right is positive"},
                "y": {"type": "number", "minimum": -1, "maximum": 1, "description": "Up is positive"},
                "duration_ms": duration_schema()
            }, "required": ["stick", "x", "y"], "additionalProperties": false}
        },
        {
            "name": "touch",
            "description": "Tap the GamePad's touch screen, or drag in a straight line when to_x and to_y are given. Positions are on the 854x480 GamePad screen from its top left; if a gamepad screenshot has another size, scale them. Needs the remote-control Aroma plugin.",
            "annotations": input_annotations(),
            "inputSchema": {"type": "object", "properties": {
                "x": {"type": "integer", "minimum": 0, "maximum": 853},
                "y": {"type": "integer", "minimum": 0, "maximum": 479},
                "to_x": {"type": "integer", "minimum": 0, "maximum": 853},
                "to_y": {"type": "integer", "minimum": 0, "maximum": 479},
                "duration_ms": duration_schema()
            }, "required": ["x", "y"], "additionalProperties": false}
        },
        {
            "name": "input_sequence",
            "description": "Run timed GamePad input steps one after the other on the console, so network delay does not change their timing. Each step holds everything it names for duration_ms; a step with only duration_ms waits. At most 60 seconds in total. Needs the remote-control Aroma plugin.",
            "annotations": input_annotations(),
            "inputSchema": {"type": "object", "properties": {
                "steps": {"type": "array", "minItems": 1, "maxItems": remote::MAX_STEPS, "items": {"type": "object", "properties": {
                    "duration_ms": duration_schema(),
                    "buttons": buttons_schema(),
                    "left_stick": position_schema("number", -1, 1, "[x, y], right and up are positive"),
                    "right_stick": position_schema("number", -1, 1, "[x, y], right and up are positive"),
                    "touch": position_schema("integer", 0, 853, "[x, y] on the 854x480 GamePad screen")
                }, "required": ["duration_ms"], "additionalProperties": false}}
            }, "required": ["steps"], "additionalProperties": false}
        }
    ])
}

fn validate_arguments(name: &str, arguments: &Value) -> Result<(), String> {
    let object = arguments.as_object().ok_or("arguments must be an object")?;

    let (allowed, required): (&[&str], &[&str]) = match name {
        "console_info" | "crash_report" | "memory_regions" => (&[], &[]),
        "read_memory" => (&["address", "length"], &["address", "length"]),
        "run_program" => (
            &[
                "program",
                "until",
                "out",
                "timeout_seconds",
                "settle_seconds",
            ],
            &["program", "until", "out"],
        ),
        "launch_program" => (&["program", "timeout_seconds"], &["program"]),
        "bsp_catalog" | "bsp_led_status" => (&[], &[]),
        "bsp_read" => (&["attribute"], &["attribute"]),
        "bsp_pulse_led" => (&["color", "value", "duration_ms"], &[]),
        "bsp_restore_led" => (&["ticket"], &["ticket"]),
        "list_sd" => (&["path", "offset"], &["path"]),
        "download_sd_file" => (
            &["path", "local_path", "max_bytes"],
            &["path", "local_path", "max_bytes"],
        ),
        "screenshot" => (&["screen", "save_to"], &["screen"]),
        "press_buttons" => (&["buttons", "duration_ms"], &["buttons"]),
        "move_stick" => (&["stick", "x", "y", "duration_ms"], &["stick", "x", "y"]),
        "touch" => (&["x", "y", "to_x", "to_y", "duration_ms"], &["x", "y"]),
        "input_sequence" => (&["steps"], &["steps"]),
        _ => return Err(format!("unknown tool: {name}")),
    };

    if let Some(key) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("unknown argument `{key}` for {name}"));
    }

    if let Some(key) = required.iter().find(|key| !object.contains_key(**key)) {
        return Err(format!("{name} requires `{key}`"));
    }

    let string = |key: &str| -> Result<&str, String> {
        object
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{key} must be a string"))
    };

    let integer = |key: &str| -> Result<u64, String> {
        object
            .get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| format!("{key} must be a nonnegative integer"))
    };

    match name {
        "read_memory" => {
            let address = string("address")?;
            if address.is_empty() || address.len() > 10 {
                return Err("address must contain 1 to 10 characters".into());
            }

            parse_address(&Value::String(address.to_owned()))?;

            if integer("length")? > u64::from(MAX_MEMORY_READ) {
                return Err(format!("length must not exceed {MAX_MEMORY_READ}"));
            }
        }
        "run_program" => {
            if string("program")?.is_empty() || string("out")?.is_empty() {
                return Err("program and out must be nonempty paths".into());
            }

            if string("until")?.is_empty() {
                return Err("until must be nonempty literal marker text".into());
            }

            let timeout = numeric_argument(object, "timeout_seconds", 60.0)?;
            let settle = numeric_argument(object, "settle_seconds", 2.0)?;

            if timeout <= 0.0
                || timeout > 600.0
                || settle < 0.0
                || settle > 599.0
                || settle >= timeout
            {
                let message = "timeout_seconds must be greater than 0 and at most 600, \
                    and settle_seconds must be nonnegative and less than timeout_seconds";
                return Err(message.into());
            }
        }
        "launch_program" => {
            if string("program")?.is_empty() {
                return Err("program must be a nonempty local path".into());
            }

            let timeout = numeric_argument(object, "timeout_seconds", 60.0)?;
            if timeout <= 0.0 || timeout > 600.0 {
                return Err("timeout_seconds must be greater than 0 and at most 600".into());
            }
        }
        "bsp_read" => {
            let attribute = string("attribute")?;
            if protocol::BspAttribute::from_name(attribute)
                .is_none_or(|parsed| parsed.name() != attribute)
            {
                return Err(format!("unsupported BSP attribute `{attribute}`"));
            }
        }
        "bsp_pulse_led" => {
            match (object.get("color"), object.get("value")) {
                (Some(_), None) => {
                    if !matches!(string("color")?, "blue" | "red" | "purple" | "orange") {
                        return Err("color must be blue, red, purple, or orange".into());
                    }
                }
                (None, Some(value)) => {
                    if value
                        .as_u64()
                        .is_none_or(|value| u64::from(protocol::BSP_LED_MASK) < value)
                    {
                        return Err("value must be an integer from 0 to 63 (0x3f)".into());
                    }
                }
                _ => return Err("give exactly one of color or value".into()),
            }

            if let Some(duration) = object.get("duration_ms")
                && duration
                    .as_u64()
                    .is_none_or(|value| value != 0 && !(100..=5000).contains(&value))
            {
                return Err("duration_ms must be 0 (hold) or an integer from 100 to 5000".into());
            }
        }
        "bsp_restore_led" => {
            if object["ticket"]
                .as_u64()
                .is_none_or(|ticket| ticket == 0 || ticket > u64::from(u32::MAX))
            {
                return Err("ticket must be a nonzero 32-bit integer".into());
            }
        }
        "list_sd" => {
            validate_sd_path(string("path")?)?;

            if let Some(offset) = object.get("offset")
                && offset
                    .as_u64()
                    .is_none_or(|value| value > u64::from(u32::MAX))
            {
                return Err("offset must be a u32 nonnegative integer".into());
            }
        }
        "download_sd_file" => {
            let path = string("path")?;
            validate_sd_path(path)?;

            if path == "/vol/external01" {
                return Err("download_sd_file needs a file path below /vol/external01".into());
            }

            if string("local_path")?.is_empty() || string("local_path")?.len() > 4096 {
                return Err("local_path must contain 1 to 4096 bytes".into());
            }

            if integer("max_bytes")? > u64::from(MAX_SD_DOWNLOAD) {
                return Err(format!("max_bytes must not exceed {MAX_SD_DOWNLOAD}"));
            }
        }
        _ => {}
    }

    Ok(())
}

fn numeric_argument(
    object: &serde_json::Map<String, Value>,
    key: &str,
    default: f64,
) -> Result<f64, String> {
    let Some(value) = object.get(key) else {
        return Ok(default);
    };
    value
        .as_f64()
        .filter(|number| number.is_finite())
        .ok_or_else(|| format!("{key} must be a finite number"))
}

fn validate_sd_path(path: &str) -> Result<(), String> {
    let prefix = "/vol/external01";
    let bytes = path.as_bytes();

    if path.len() > 255
        || !path.is_ascii()
        || !path.starts_with(prefix)
        || (path.len() > prefix.len() && !path[prefix.len()..].starts_with('/'))
        || bytes
            .iter()
            .any(|byte| !(0x20..=0x7e).contains(byte) || *byte == b'\\')
    {
        return Err("path must be a canonical ASCII path under /vol/external01".into());
    }

    if path.len() == prefix.len() {
        return Ok(());
    }

    let suffix = &path[prefix.len() + 1..];
    if suffix.is_empty()
        || suffix
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err("path must not contain empty, . or .. components".into());
    }

    Ok(())
}

fn parse_address(value: &Value) -> Result<u32, String> {
    match value {
        Value::String(text) => {
            let parsed =
                if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                    u32::from_str_radix(hex, 16)
                } else {
                    text.parse::<u32>()
                };
            parsed.map_err(|_| {
                "address must be a u32 decimal or 0x-prefixed hexadecimal value".into()
            })
        }
        _ => Err("address must be a number or string".into()),
    }
}

struct PartialOutput {
    path: PathBuf,
    file: File,
    complete: bool,
}

impl Drop for PartialOutput {
    fn drop(&mut self) {
        if !self.complete {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn download_sd(
    client: &mut Client,
    remote: &str,
    local: &Path,
    max_bytes: u32,
) -> Result<u32, String> {
    download_sd_with(local, max_bytes, |offset| {
        client
            .read_sd(remote, offset, MAX_READ)
            .map_err(|error| error.to_string())
    })
}

fn download_sd_with(
    local: &Path,
    max_bytes: u32,
    mut read_part: impl FnMut(u32) -> Result<SdRead, String>,
) -> Result<u32, String> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(local)
        .map_err(|error| format!("{}: {error}", local.display()))?;

    let mut output = PartialOutput {
        path: local.to_owned(),
        file,
        complete: false,
    };

    let mut offset = 0u32;
    let mut expected_size = None;

    loop {
        match read_part(offset)? {
            SdRead::Data { size, bytes } => {
                if expected_size.is_some_and(|expected| expected != size) {
                    return Err(format!(
                        "remote file changed size during download ({} to {size})",
                        expected_size.unwrap()
                    ));
                }

                expected_size = Some(size);
                if size > max_bytes {
                    return Err(format!(
                        "remote file is {size} bytes, above max_bytes {max_bytes}"
                    ));
                }

                let expected = size.saturating_sub(offset).min(MAX_READ) as usize;
                if bytes.len() != expected {
                    return Err(format!(
                        "expected {expected} bytes at offset {offset:#x}, received {}",
                        bytes.len()
                    ));
                }

                output
                    .file
                    .write_all(&bytes)
                    .map_err(|error| format!("{}: {error}", local.display()))?;

                offset = offset
                    .checked_add(bytes.len() as u32)
                    .ok_or("download size exceeds 4 GiB")?;

                if offset == size {
                    output
                        .file
                        .flush()
                        .map_err(|error| format!("{}: {error}", local.display()))?;
                    output.complete = true;
                    return Ok(offset);
                }

                if bytes.is_empty() {
                    return Err(format!("remote read stopped at {offset:#x} of {size:#x}"));
                }
            }
            SdRead::Refused => return Err("agent refused the SD path".into()),
            SdRead::Failed(status) => {
                return Err(format!("console file system returned {status:#010x}"));
            }
        }
    }
}

fn console_address() -> Result<String, String> {
    std::env::var("WIIU_CONSOLE")
        .ok()
        .filter(|console| !console.trim().is_empty())
        .ok_or_else(|| {
            "WIIU_CONSOLE is not set: give the server the console's address in its environment"
                .into()
        })
}

fn call_tool(name: &str, arguments: &Value) -> Result<Value, String> {
    validate_arguments(name, arguments)?;

    if name == "bsp_catalog" {
        return Ok(bsp_catalog());
    }

    if let Some(steps) = remote_control::steps(name, arguments)? {
        return remote_control::input(&console_address()?, &steps);
    }

    let console = console_address()?;
    if name == "run_program" {
        return run_program(&console, arguments);
    }

    if name == "launch_program" {
        return launch_program(&console, arguments);
    }

    let target = format_target(&console);
    let mut client = Client::connect(target.as_str(), CONNECT_TIMEOUT)
        .map_err(|error| format!("cannot connect to {target}: {error}"))?;

    match name {
        "console_info" => {
            let info = client.hello().map_err(|e| format!("hello: {e}"))?;
            let crash = client
                .crash_report()
                .map_err(|e| format!("crash report: {e}"))?;
            Ok(json!({
                "agent": info.name,
                "protocol_version": info.version,
                "crashes_since_agent_start": crash.number
            }))
        }
        "crash_report" => {
            let report = client
                .crash_report()
                .map_err(|e| format!("crash report: {e}"))?;
            Ok(json!({"crash_number": report.number, "text": report.text}))
        }
        "memory_regions" => {
            let regions = client
                .memory_regions()
                .map_err(|e| format!("memory regions: {e}"))?;
            let regions: Vec<_> = regions
                .into_iter()
                .map(|region| {
                    let method = match region.method {
                        ReadMethod::KernelRead32 => "kernel_read32",
                        ReadMethod::McpLoads => "mcp_loads",
                    };
                    json!({
                        "start": format!("0x{:08x}", region.start),
                        "end_exclusive": format!("0x{:08x}", region.end_exclusive),
                        "method": method
                    })
                })
                .collect();

            Ok(json!({"address_space": "IOSU", "regions": regions}))
        }
        "bsp_read" => {
            let name = arguments["attribute"]
                .as_str()
                .expect("validated attribute");
            let attribute =
                protocol::BspAttribute::from_name(name).expect("validated BSP attribute");

            let bytes = client
                .read_bsp(attribute)
                .map_err(|error| format!("read BSP {name}: {error}"))?;
            if bytes.len() != attribute.size() {
                return Err(format!(
                    "read BSP {name}: expected {} bytes, received {}",
                    attribute.size(),
                    bytes.len()
                ));
            }

            Ok(json!({
                "attribute": attribute.name(),
                "id": format!("0x{:08x}", attribute.id()),
                "entity": attribute.entity(),
                "size": attribute.size(),
                "bytes_hex": bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>()
            }))
        }
        "bsp_pulse_led" => {
            let color_name = arguments["color"].as_str();
            let color = match color_name {
                Some("blue") => protocol::BSP_LED_BLUE,
                Some("red") => protocol::BSP_LED_RED,
                Some("purple") => protocol::BSP_LED_PURPLE,
                Some("orange") => protocol::BSP_LED_ORANGE,
                Some(_) => unreachable!("color is validated"),
                None => arguments["value"].as_u64().expect("validated value") as u32,
            };

            let duration_ms = arguments
                .get("duration_ms")
                .and_then(Value::as_u64)
                .unwrap_or(1000) as u32;
            let ticket = client
                .pulse_led(color, duration_ms)
                .map_err(|error| format!("queue LED preview: {error}"))?;

            Ok(json!({
                "ticket": ticket,
                "color": color_name,
                "color_raw": format!("0x{color:02x}"),
                "duration_ms": duration_ms,
                "held": duration_ms == 0,
                "restores_original": true,
                "state": "queued"
            }))
        }
        "bsp_restore_led" => {
            let ticket = arguments["ticket"].as_u64().expect("validated ticket") as u32;
            client
                .restore_led(ticket)
                .map_err(|error| format!("restore LED: {error}"))?;
            Ok(json!({ "ticket": ticket, "restore_requested": true }))
        }
        "bsp_led_status" => {
            let status = client
                .bsp_led_status()
                .map_err(|error| format!("LED status: {error}"))?;
            Ok(bsp_led_status_value(status))
        }
        "list_sd" => {
            let path = arguments["path"].as_str().expect("validated path");
            let offset = arguments.get("offset").and_then(Value::as_u64).unwrap_or(0) as u32;

            match client
                .list_sd(path, offset)
                .map_err(|error| format!("list {path}: {error}"))?
            {
                SdList::Entries {
                    next_offset,
                    entries,
                } => {
                    let entries = entries
                        .into_iter()
                        .map(|entry| {
                            json!({
                                "name": entry.name,
                                "directory": entry.directory,
                                "size": entry.size
                            })
                        })
                        .collect::<Vec<_>>();
                    Ok(json!({
                        "path": path,
                        "next_offset": next_offset,
                        "entries": entries
                    }))
                }
                SdList::Failed(status) => Err(format!(
                    "list {path}: the console file system returned {status:#010x}"
                )),
            }
        }
        "download_sd_file" => {
            let remote = arguments["path"].as_str().expect("validated path");
            let local = PathBuf::from(
                arguments["local_path"]
                    .as_str()
                    .expect("validated local path"),
            );
            let limit = arguments["max_bytes"]
                .as_u64()
                .expect("validated max_bytes") as u32;

            client.set_deadline(Some(Instant::now() + SD_DOWNLOAD_TIMEOUT));
            let bytes = download_sd(&mut client, remote, &local, limit)?;
            Ok(json!({"remote_path": remote, "local_path": local, "bytes_written": bytes}))
        }
        "read_memory" => {
            let address = parse_address(arguments.get("address").ok_or("missing address")?)?;
            let length = arguments
                .get("length")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("length must be an integer from 0 to 16384")?;

            let bytes = client
                .read_memory(address, length)
                .map_err(|e| format!("read memory: {e}"))?;
            let hex = bytes
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<Vec<_>>()
                .join(" ");

            Ok(json!({"address": format!("0x{address:08x}"), "length": bytes.len(), "hex": hex}))
        }
        _ => unreachable!(),
    }
}

fn run_program(console: &str, arguments: &Value) -> Result<Value, String> {
    let program = arguments
        .get("program")
        .and_then(Value::as_str)
        .ok_or("program must be a path string")?;
    let until = arguments
        .get("until")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("until must be nonempty literal marker text")?;
    let out = arguments
        .get("out")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or("out must be a new local directory path")?;
    let timeout = seconds_arg(arguments, "timeout_seconds", 60.0)?;
    let settle = seconds_arg(arguments, "settle_seconds", 2.0)?;

    if timeout > 600.0 || timeout <= 0.0 {
        return Err("timeout_seconds must be greater than 0 and at most 600".into());
    }

    if settle < 0.0 || settle >= timeout {
        return Err("settle_seconds must be nonnegative and less than timeout_seconds".into());
    }

    let run_options = RunOptions {
        program: PathBuf::from(program),
        until: until.to_string(),
        timeout: Duration::from_secs_f64(timeout),
        settle: Duration::from_secs_f64(settle),
        out: PathBuf::from(out),
        wiiload: PathBuf::from("builtin"),
        elf: None,
        ports: Ports::default(),
    };

    let control = RunControl::new(Arc::new(|_| {}));
    let result = runner::execute(console, run_options, control)?;
    Ok(json!({
        "outcome": result.outcome,
        "exit_code": result.exit_code,
        "elapsed_ms": result.elapsed_ms,
        "output_directory": result.out,
        "matched_line": result.matched_line,
        "error": result.error
    }))
}

fn launch_program(console: &str, arguments: &Value) -> Result<Value, String> {
    let program = PathBuf::from(arguments["program"].as_str().expect("validated program"));
    let timeout = seconds_arg(arguments, "timeout_seconds", 60.0)?;
    let receipt = runner::launch(
        console,
        &program,
        Duration::from_secs_f64(timeout),
        RunControl::default(),
    )?;
    Ok(json!({
        "program": receipt.program,
        "bytes": receipt.bytes,
        "elapsed_ms": receipt.elapsed_ms,
        "execution_confirmed": receipt.execution_confirmed
    }))
}

fn bsp_catalog() -> Value {
    let attributes: Vec<_> = protocol::BspAttribute::ALL
        .iter()
        .map(|attribute| {
            json!({
                "id": format!("0x{:08x}", attribute.id()),
                "name": attribute.name(),
                "entity": attribute.entity(),
                "size": attribute.size()
            })
        })
        .collect();
    json!({"source": "IOS-BSP attribute catalog", "attributes": attributes})
}

fn bsp_led_status_value(status: protocol::BspLedStatus) -> Value {
    let state = match status.state {
        protocol::BspLedState::Idle => "idle",
        protocol::BspLedState::Queued => "queued",
        protocol::BspLedState::Active => "active",
        protocol::BspLedState::Restored => "restored",
        protocol::BspLedState::Failed => "failed",
        protocol::BspLedState::Cancelled => "cancelled",
    };

    json!({
        "ticket": status.ticket,
        "state": state,
        "error": status.error,
        "color_raw": format!("0x{:02x}", status.color),
        "original_raw": format!("0x{:02x}", status.original),
        "duration_ms": status.duration_ms
    })
}

fn seconds_arg(arguments: &Value, key: &str, default: f64) -> Result<f64, String> {
    let Some(value) = arguments.get(key) else {
        return Ok(default);
    };

    value
        .as_f64()
        .filter(|seconds| seconds.is_finite())
        .ok_or_else(|| format!("{key} must be a finite number"))
}

fn format_target(console: &str) -> String {
    if console.parse::<std::net::SocketAddr>().is_ok() {
        return console.to_string();
    }

    match console.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(address)) => format!("[{address}]:{}", protocol::DEFAULT_PORT),
        Ok(std::net::IpAddr::V4(address)) => format!("{address}:{}", protocol::DEFAULT_PORT),
        Err(_) => match console.rsplit_once(':') {
            Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok() => {
                console.to_string()
            }
            _ => format!("{console}:{}", protocol::DEFAULT_PORT),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initialize_advertises_mcp_tools() {
        let response = handle(json!({"jsonrpc":"2.0", "id":1, "method":"initialize"})).unwrap();
        assert_eq!(response["result"]["protocolVersion"], MCP_VERSION);
        assert_eq!(response["result"]["serverInfo"]["name"], "cafe-debug");
    }

    #[test]
    fn tools_have_schemas_and_say_whether_they_change_the_console() {
        let listed = tools().as_array().unwrap().clone();
        let names: Vec<_> = listed
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();

        assert_eq!(
            names,
            [
                "console_info",
                "crash_report",
                "memory_regions",
                "read_memory",
                "run_program",
                "list_sd",
                "download_sd_file",
                "launch_program",
                "bsp_catalog",
                "bsp_read",
                "bsp_pulse_led",
                "bsp_restore_led",
                "bsp_led_status",
                "screenshot",
                "press_buttons",
                "move_stick",
                "touch",
                "input_sequence"
            ]
        );

        let read = &listed[3]["inputSchema"];

        assert_eq!(read["required"], json!(["address", "length"]));
        assert_eq!(read["properties"]["length"]["maximum"], 16384);

        for tool in &listed {
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }

        assert_eq!(listed[5]["name"], "list_sd");
        assert_eq!(listed[6]["name"], "download_sd_file");
        assert_eq!(listed[7]["name"], "launch_program");
        assert_eq!(listed[8]["annotations"]["readOnlyHint"], true);
        assert_eq!(listed[9]["annotations"]["readOnlyHint"], true);
        assert_eq!(listed[10]["annotations"]["readOnlyHint"], false);
        assert_eq!(listed[11]["annotations"]["readOnlyHint"], false);
        assert_eq!(listed[12]["annotations"]["readOnlyHint"], true);
        assert_eq!(listed[13]["annotations"]["readOnlyHint"], true);
        for tool in &listed[14..] {
            assert_eq!(tool["annotations"]["readOnlyHint"], false);
        }
    }

    #[test]
    fn notifications_have_no_response_and_unknown_methods_fail() {
        assert!(handle(json!({"jsonrpc":"2.0", "method":"notifications/initialized"})).is_none());
        let response = handle(json!({"jsonrpc":"2.0", "id":"x", "method":"missing"})).unwrap();
        assert_eq!(response["error"]["code"], -32601);
    }

    #[test]
    fn json_rpc_rejects_malformed_requests_and_ignores_notifications() {
        assert_eq!(handle(json!(null)).unwrap()["error"]["code"], -32600);
        assert_eq!(
            handle(json!({"jsonrpc":"1.0","id":1,"method":"ping"})).unwrap()["error"]["code"],
            -32600
        );

        let request = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":[]});
        assert_eq!(handle(request).unwrap()["error"]["code"], -32602);

        let request = json!({"jsonrpc":"2.0","id":1,"method":"notifications/initialized"});
        assert_eq!(handle(request).unwrap()["error"]["code"], -32600);
        let batch = handle(json!([
            {"jsonrpc":"2.0","id":1,"method":"ping"},
            {"jsonrpc":"2.0","method":"notifications/initialized"}
        ]))
        .unwrap();

        assert_eq!(batch.as_array().unwrap().len(), 1);
        assert_eq!(handle(json!([])).unwrap()["error"]["code"], -32600);
    }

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

    #[test]
    fn address_parser_accepts_decimal_and_hex() {
        assert_eq!(parse_address(&json!("0x50000000")).unwrap(), 0x50000000);
        assert!(parse_address(&json!("-1")).is_err());
        assert!(parse_address(&json!("0x100000000")).is_err());
    }

    #[test]
    fn tool_arguments_match_strict_schemas() {
        assert!(validate_arguments("console_info", &json!({})).is_ok());
        assert!(validate_arguments("console_info", &json!({"extra": 1})).is_err());

        assert!(validate_arguments("launch_program", &json!({"program":"build/test.rpx"})).is_ok());
        assert!(
            validate_arguments(
                "launch_program",
                &json!({"program":"build/test.rpx","timeout_seconds":600.0})
            )
            .is_ok()
        );
        assert!(
            validate_arguments(
                "launch_program",
                &json!({"program":"build/test.rpx","timeout_seconds":0})
            )
            .is_err()
        );

        assert!(validate_arguments("bsp_catalog", &json!({})).is_ok());
        assert!(validate_arguments("bsp_catalog", &json!({"attribute":"os_version"})).is_err());

        assert!(validate_arguments("bsp_read", &json!({"attribute":"notification_led"})).is_ok());
        assert!(validate_arguments("bsp_read", &json!({"attribute":"unknown"})).is_err());
        assert!(validate_arguments("bsp_read", &json!({"attribute":"Sys/OsVersion"})).is_err());

        assert!(validate_arguments("bsp_pulse_led", &json!({"color":"blue"})).is_ok());
        assert!(
            validate_arguments(
                "bsp_pulse_led",
                &json!({"color":"purple","duration_ms":5000})
            )
            .is_ok()
        );
        assert!(validate_arguments("bsp_pulse_led", &json!({"color":"green"})).is_err());
        assert!(validate_arguments("bsp_pulse_led", &json!({"color":"orange"})).is_ok());
        assert!(
            validate_arguments("bsp_pulse_led", &json!({"value":0x3f,"duration_ms":0})).is_ok()
        );
        assert!(validate_arguments("bsp_pulse_led", &json!({"value":0x40})).is_err());
        assert!(validate_arguments("bsp_pulse_led", &json!({})).is_err());
        assert!(validate_arguments("bsp_pulse_led", &json!({"color":"red","value":8})).is_err());
        assert!(
            validate_arguments("bsp_pulse_led", &json!({"color":"red","duration_ms":50})).is_err()
        );

        assert!(validate_arguments("bsp_restore_led", &json!({"ticket":3})).is_ok());
        assert!(validate_arguments("bsp_restore_led", &json!({"ticket":0})).is_err());
        assert!(validate_arguments("bsp_restore_led", &json!({})).is_err());

        assert!(
            validate_arguments("bsp_pulse_led", &json!({"color":"red","duration_ms":99})).is_err()
        );
        assert!(validate_arguments("bsp_pulse_led", &json!({"color":"blue","write":1})).is_err());

        assert!(
            validate_arguments(
                "launch_program",
                &json!({"program":"build/test.rpx","unexpected":true})
            )
            .is_err()
        );

        assert!(
            validate_arguments(
                "read_memory",
                &json!({"address":"0x50000000","length":16384})
            )
            .is_ok()
        );
        assert!(
            validate_arguments("read_memory", &json!({"address":0x50000000u32,"length":1}))
                .is_err()
        );
        assert!(
            validate_arguments(
                "read_memory",
                &json!({"address":"0x50000000","length":16385})
            )
            .is_err()
        );

        assert!(
            validate_arguments(
                "list_sd",
                &json!({"path":"/vol/external01/apps","offset":16})
            )
            .is_ok()
        );
        assert!(validate_arguments("list_sd", &json!({"path":"/vol/external01/../otp"})).is_err());
        assert!(
            validate_arguments(
                "list_sd",
                &json!({"path":"/vol/external01/apps","unexpected":true})
            )
            .is_err()
        );

        let download = json!({
            "path": "/vol/external01/app/file.rpx",
            "local_path": "/tmp/file.rpx",
            "max_bytes": 1024
        });
        assert!(validate_arguments("download_sd_file", &download).is_ok());

        let download_overwrite = json!({
            "path": "/vol/external01/app/file.rpx",
            "local_path": "/tmp/file.rpx",
            "max_bytes": 1024,
            "overwrite": true
        });
        assert!(validate_arguments("download_sd_file", &download_overwrite).is_err());

        assert!(
            validate_arguments(
                "download_sd_file",
                &json!({"path":"/vol/external01","local_path":"/tmp/file","max_bytes":1})
            )
            .is_err()
        );
        assert!(
            validate_arguments(
                "run_program",
                &json!({"program":"x.rpx","until":"done","out":"out","settle_seconds":599.1})
            )
            .is_err()
        );
    }

    #[test]
    fn run_outcome_uses_runner_json_names() {
        assert_eq!(
            serde_json::to_value(runner::Outcome::UploadFailed).unwrap(),
            "upload_failed"
        );
        assert_eq!(
            serde_json::to_value(runner::Outcome::ConnectionLost).unwrap(),
            "connection_lost"
        );
    }

    #[test]
    fn bsp_catalog_is_offline_and_matches_documented_names_and_sizes() {
        let catalog = call_tool("bsp_catalog", &json!({})).unwrap();
        let attributes = catalog["attributes"].as_array().unwrap();
        let actual: Vec<_> = attributes
            .iter()
            .map(|attribute| {
                (
                    attribute["name"].as_str().unwrap(),
                    attribute["size"].as_u64().unwrap(),
                )
            })
            .collect();

        assert_eq!(
            actual,
            [
                ("board_revision", 2),
                ("asic_revision", 8),
                ("device_presence", 4),
                ("power_mode", 4),
                ("iop_clock", 8),
                ("cpu_util", 4),
                ("smc_revision", 1),
                ("notification_led", 1),
                ("rtc_revision", 4),
                ("rtc_counter", 4),
                ("rtc_low_battery", 4),
                ("ppc_summary", 16),
                ("ppc_core0_properties", 21),
                ("ppc_core1_properties", 21),
                ("ppc_core2_properties", 21),
                ("os_version", 148),
                ("system_clock", 8),
                ("fan_mode", 4),
                ("fan_power", 4),
                ("power_failure_state", 1),
                ("rtc_sram", 64),
                ("system_error", 8),
                ("drh_reset_support", 4),
                ("wake_timer", 4),
                ("wake_timer_enabled", 4),
                ("woke_by_timer", 4),
                ("off_timer", 4),
                ("off_timer_enabled", 4),
                ("ddr_counters", 64)
            ]
        );
    }

    #[test]
    fn bsp_led_status_serializes_all_fields_with_raw_bytes() {
        let value = bsp_led_status_value(protocol::BspLedStatus {
            ticket: 7,
            state: protocol::BspLedState::Restored,
            error: -5,
            color: protocol::BSP_LED_PURPLE,
            original: 0xa5,
            duration_ms: 1200,
        });

        assert_eq!(
            value,
            json!({
                "ticket": 7,
                "state": "restored",
                "error": -5,
                "color_raw": "0x28",
                "original_raw": "0xa5",
                "duration_ms": 1200
            })
        );
    }

    fn test_directory() -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("cafe-debug-mcp-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn download_streams_bounded_chunks_without_overwriting() {
        let directory = test_directory();
        let local = directory.join("dump.bin");
        let size = MAX_READ + 3;
        let mut calls = Vec::new();
        let bytes = download_sd_with(&local, size, |offset| {
            calls.push(offset);

            let chunk = if offset == 0 { MAX_READ as usize } else { 3 };
            Ok(SdRead::Data {
                size,
                bytes: vec![0x5a; chunk],
            })
        })
        .unwrap();

        assert_eq!(bytes, size);
        assert_eq!(calls, [0, MAX_READ]);
        assert_eq!(std::fs::metadata(&local).unwrap().len(), u64::from(size));

        let protected = directory.join("existing.bin");
        std::fs::write(&protected, b"keep").unwrap();

        assert!(
            download_sd_with(&protected, 100, |_| panic!(
                "must not read when create_new fails"
            ))
            .is_err()
        );
        assert_eq!(std::fs::read(&protected).unwrap(), b"keep");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn download_removes_partial_file_on_size_change_or_refusal() {
        let directory = test_directory();
        let local = directory.join("unstable.bin");
        let mut calls = 0;
        let failure = download_sd_with(&local, MAX_READ + 10, |_| {
            calls += 1;

            if calls == 1 {
                Ok(SdRead::Data {
                    size: MAX_READ + 1,
                    bytes: vec![1; MAX_READ as usize],
                })
            } else {
                Ok(SdRead::Data {
                    size: MAX_READ + 2,
                    bytes: vec![2; 2],
                })
            }
        });

        assert!(failure.unwrap_err().contains("changed size"));
        assert!(!local.exists());

        let refused = directory.join("refused.bin");

        assert!(download_sd_with(&refused, 100, |_| Ok(SdRead::Refused)).is_err());
        assert!(!refused.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn unknown_tools_are_rejected_without_connecting() {
        assert!(
            call_tool("restart", &json!({}))
                .unwrap_err()
                .contains("unknown tool")
        );
        assert!(call_tool("write_file", &json!({})).is_err());
        assert!(call_tool("run_program", &json!({"timeout_seconds": 0})).is_err());
    }
}
