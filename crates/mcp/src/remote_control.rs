//! The tools that need the `remote-control` Aroma plugin
use std::fs::OpenOptions;
use std::io::Write;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use remote::{Image, Remote, Screen, Step};
use serde_json::{Map, Value, json};

use crate::{console_address, validate_arguments};

/// A wider image is halved for the client, which keeps a 1080p frame below the size clients refuse
const MAX_WIDTH: u32 = 1280;

pub fn input_annotations() -> Value {
    json!({"readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": true})
}

pub fn duration_schema() -> Value {
    json!({"type": "integer", "minimum": remote::MIN_STEP_MS, "maximum": remote::MAX_TOTAL_MS, "default": remote::DEFAULT_MS})
}

pub fn buttons_schema() -> Value {
    let names: Vec<_> = remote::BUTTONS.iter().map(|(name, _)| *name).collect();
    json!({"type": "array", "minItems": 1, "uniqueItems": true, "items": {"type": "string", "enum": names},
        "description": "left, right, up and down are the D-pad; stick_l and stick_r press a stick in; home does not open the HOME Menu"})
}

pub fn position_schema(kind: &str, min: i32, max: i32, description: &str) -> Value {
    json!({"type": "array", "minItems": 2, "maxItems": 2, "description": description,
        "items": {"type": kind, "minimum": min, "maximum": max}})
}

pub fn screenshot(arguments: &Value) -> Result<Value, String> {
    validate_arguments("screenshot", arguments)?;
    let name = arguments["screen"].as_str().unwrap_or_default();
    let screen = Screen::from_name(name).ok_or("screen must be tv or gamepad")?;
    let save_to = match arguments.get("save_to") {
        Some(path) => Some(
            path.as_str()
                .filter(|path| !path.is_empty())
                .ok_or("save_to must be a nonempty local path")?,
        ),
        None => None,
    };

    let mut remote = connect(&console_address()?)?;
    let title_id = remote.info().map_err(|error| error.to_string())?.title_id;
    let image = remote
        .screenshot(screen)
        .map_err(|error| error.to_string())?;
    if let Some(path) = save_to {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut file| file.write_all(&image.png()?))
            .map_err(|error| format!("{path}: {error}"))?;
    }

    image_result(name, title_id, &image, save_to).map_err(|error| format!("PNG: {error}"))
}

fn image_result(
    screen: &str,
    title_id: u64,
    image: &Image,
    saved_to: Option<&str>,
) -> std::io::Result<Value> {
    let halved = (image.width > MAX_WIDTH).then(|| image.halved());
    let shown = halved.as_ref().unwrap_or(image);
    let details = json!({
        "screen": screen,
        "title_id": format!("{title_id:016x}"),
        "width": shown.width,
        "height": shown.height,
        "full_width": image.width,
        "full_height": image.height,
        "saved_to": saved_to
    });
    Ok(json!({
        "content": [
            {"type": "image", "data": STANDARD.encode(shown.png()?), "mimeType": "image/png"},
            {"type": "text", "text": details.to_string()}
        ],
        "structuredContent": details
    }))
}

fn connect(console: &str) -> Result<Remote, String> {
    Remote::connect(&remote::address(console)).map_err(|error| error.to_string())
}

pub fn input(console: &str, steps: &[Step]) -> Result<Value, String> {
    let result = connect(console)?
        .input(steps)
        .map_err(|error| error.to_string())?;
    Ok(json!({
        "duration_ms": steps.iter().map(|step| step.duration_ms).sum::<u32>(),
        "samples_read": result.samples
    }))
}

/// The steps an input tool asks for, or None for another tool. The arguments' names are validated.
pub fn steps(tool: &str, arguments: &Value) -> Result<Option<Vec<Step>>, String> {
    let object = arguments.as_object().ok_or("arguments must be an object")?;
    let steps = match tool {
        "press_buttons" => vec![Step {
            duration_ms: duration(object)?,
            buttons: buttons(&object["buttons"])?,
            ..Step::default()
        }],
        "move_stick" => {
            let position = (number(&object["x"])?, number(&object["y"])?);
            let mut step = Step {
                duration_ms: duration(object)?,
                ..Step::default()
            };
            match object["stick"].as_str() {
                Some("left") => step.left_stick = position,
                Some("right") => step.right_stick = position,
                _ => return Err("stick must be left or right".into()),
            }
            vec![step]
        }
        "touch" => {
            let from = (pixel(&object["x"])?, pixel(&object["y"])?);
            let duration_ms = duration(object)?;
            match (object.get("to_x"), object.get("to_y")) {
                (Some(x), Some(y)) => remote::drag(from, (pixel(x)?, pixel(y)?), duration_ms),
                (None, None) => vec![Step {
                    duration_ms,
                    touch: Some(from),
                    ..Step::default()
                }],
                _ => return Err("a drag needs both to_x and to_y".into()),
            }
        }
        "input_sequence" => object["steps"]
            .as_array()
            .ok_or("steps must be an array")?
            .iter()
            .map(sequence_step)
            .collect::<Result<_, _>>()?,
        _ => return Ok(None),
    };
    remote::check(&steps)?;
    Ok(Some(steps))
}

fn sequence_step(step: &Value) -> Result<Step, String> {
    let object = step.as_object().ok_or("each step must be an object")?;
    if !object.contains_key("duration_ms") {
        return Err("each step needs duration_ms".into());
    }

    let mut parsed = Step {
        duration_ms: duration(object)?,
        ..Step::default()
    };
    for (key, value) in object {
        match key.as_str() {
            "duration_ms" => {}
            "buttons" => parsed.buttons = buttons(value)?,
            "left_stick" => parsed.left_stick = position(value, number)?,
            "right_stick" => parsed.right_stick = position(value, number)?,
            "touch" => parsed.touch = Some(position(value, pixel)?),
            _ => return Err(format!("unknown argument `{key}` in a step")),
        }
    }
    Ok(parsed)
}

fn duration(object: &Map<String, Value>) -> Result<u32, String> {
    match object.get("duration_ms") {
        None => Ok(remote::DEFAULT_MS),
        Some(value) => value
            .as_u64()
            .and_then(|value| u32::try_from(value).ok())
            .ok_or_else(|| "duration_ms must be a nonnegative integer".into()),
    }
}

fn buttons(value: &Value) -> Result<u32, String> {
    let names = value
        .as_array()
        .filter(|names| !names.is_empty())
        .ok_or("buttons must be a nonempty array of names")?;
    names.iter().try_fold(0, |bits, name| {
        Ok(bits | remote::button(name.as_str().ok_or("a button must be a name")?)?)
    })
}

fn number(value: &Value) -> Result<f32, String> {
    value
        .as_f64()
        .map(|value| value as f32)
        .ok_or_else(|| "a stick position must be a number".into())
}

fn pixel(value: &Value) -> Result<u16, String> {
    value
        .as_u64()
        .and_then(|value| u16::try_from(value).ok())
        .ok_or_else(|| "a touch position must be a nonnegative integer".into())
}

fn position<T>(
    value: &Value,
    read: impl Fn(&Value) -> Result<T, String>,
) -> Result<(T, T), String> {
    match value.as_array().map(Vec::as_slice) {
        Some([x, y]) => Ok((read(x)?, read(y)?)),
        _ => Err("a position must be [x, y]".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(tool: &str, arguments: Value) -> Step {
        let steps = steps(tool, &arguments).unwrap().unwrap();
        assert_eq!(steps.len(), 1);
        steps[0]
    }

    #[test]
    fn single_inputs_become_one_step() {
        let press = one("press_buttons", json!({"buttons": ["a", "zl"]}));
        assert_eq!((press.buttons, press.duration_ms), (0x8080, 100));
        let stick = one(
            "move_stick",
            json!({"stick": "right", "x": -1, "y": 0.5, "duration_ms": 700}),
        );
        assert_eq!((stick.right_stick, stick.duration_ms), ((-1.0, 0.5), 700));
        assert_eq!(
            one("touch", json!({"x": 853, "y": 479})).touch,
            Some((853, 479))
        );
    }

    #[test]
    fn a_touch_with_a_target_is_a_drag() {
        let drag = json!({"x": 0, "y": 0, "to_x": 100, "to_y": 50, "duration_ms": 200});
        let steps = steps("touch", &drag).unwrap().unwrap();
        assert_eq!(steps.len(), 10);
        assert_eq!(steps[9].touch, Some((100, 50)));
    }

    #[test]
    fn a_sequence_keeps_its_order_and_waits() {
        let sequence = json!({"steps": [
            {"duration_ms": 50, "buttons": ["b"], "left_stick": [0, 1]},
            {"duration_ms": 300},
            {"duration_ms": 60, "touch": [10, 20]}
        ]});
        let steps = steps("input_sequence", &sequence).unwrap().unwrap();
        assert_eq!(steps[0].buttons, 0x4000);
        assert_eq!(steps[0].left_stick, (0.0, 1.0));
        assert_eq!((steps[1].buttons, steps[1].touch), (0, None));
        assert_eq!(steps[2].touch, Some((10, 20)));
    }

    #[test]
    fn wrong_input_is_refused_before_connecting() {
        for (tool, arguments) in [
            ("press_buttons", json!({"buttons": []})),
            ("press_buttons", json!({"buttons": ["start"]})),
            ("press_buttons", json!({"buttons": ["a"], "duration_ms": 5})),
            (
                "press_buttons",
                json!({"buttons": ["a"], "duration_ms": 60_001}),
            ),
            ("move_stick", json!({"stick": "up", "x": 0, "y": 0})),
            ("move_stick", json!({"stick": "left", "x": 2, "y": 0})),
            ("touch", json!({"x": 854, "y": 0})),
            ("touch", json!({"x": 1, "y": 1, "to_x": 5})),
            ("input_sequence", json!({"steps": []})),
            ("input_sequence", json!({"steps": [{"buttons": ["a"]}]})),
            (
                "input_sequence",
                json!({"steps": [{"duration_ms": 50, "button": "a"}]}),
            ),
            (
                "input_sequence",
                json!({"steps": [{"duration_ms": 50, "touch": [1]}]}),
            ),
        ] {
            assert!(steps(tool, &arguments).is_err(), "{tool} {arguments}");
        }
        assert!(steps("console_info", &json!({})).unwrap().is_none());
    }

    #[test]
    fn a_large_frame_is_shown_at_half_size() {
        let image = Image {
            width: 1920,
            height: 1080,
            rgb: vec![7; 1920 * 1080 * 3],
        };
        let result = image_result("tv", 0x0005_0000_1234_5678, &image, None).unwrap();
        assert_eq!(result["content"][0]["type"], "image");
        assert_eq!(result["structuredContent"]["width"], 960);
        assert_eq!(result["structuredContent"]["full_height"], 1080);
        assert_eq!(result["structuredContent"]["title_id"], "0005000012345678");
        let png = STANDARD
            .decode(result["content"][0]["data"].as_str().unwrap())
            .unwrap();
        // The width in the PNG header
        assert_eq!(png[16..20], 960u32.to_be_bytes());
    }
}
