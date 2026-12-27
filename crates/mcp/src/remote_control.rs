//! The tools that show and use the running program, through the `remote-control` Aroma plugin
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use remote::{Image, Screen, Step};
use serde_json::{Map, Value, json};

use crate::console::{Call, Console, NoRemote};
use crate::tools::{Effect, Output, Tool, arguments};

/// A wider image is halved for the client, which keeps a 1080p frame below the size clients refuse
const MAX_WIDTH: u32 = 1280;
/// Touch positions count in these pixels, whatever size the program draws at
const GAMEPAD_SIZE: (u32, u32) = (854, 480);
/// Long enough for most menus to react
const DEFAULT_DELAY_MS: u64 = 500;
/// A program that draws at all draws within this time
const FRAME_WAIT: Duration = Duration::from_millis(1000);
/// Enough for one lost packet. The display is there when the plugin is not
const PLUGIN_PATIENCE: Duration = Duration::from_millis(1500);

/// Turns an input tool's arguments into steps
type ReadSteps = fn(&Map<String, Value>) -> Result<Vec<Step>, String>;

pub fn tools() -> Vec<Tool> {
    let screen = || json!({"type": "string", "enum": ["tv", "gamepad"]});
    let delay = |default: u64, description: &str| json!({"type": "integer", "minimum": 0, "maximum": 60_000, "default": default, "description": description});
    let duration = json!({"type": "integer", "minimum": remote::MIN_STEP_MS, "maximum": remote::MAX_TOTAL_MS, "default": remote::DEFAULT_MS});
    let names: Vec<_> = remote::BUTTONS.iter().map(|(name, _)| *name).collect();
    let buttons = json!({"type": "array", "minItems": 1, "items": {"type": "string", "enum": names},
        "description": "Held together. left, right, up and down are the D-pad; stick_l and stick_r press a stick in. home does not open the HOME Menu"});
    let pair = |kind: &str, min: i32, max: i32, description: &str| {
        json!({"type": "array", "minItems": 2, "maxItems": 2, "description": description,
            "items": {"type": kind, "minimum": min, "maximum": max}})
    };
    let stick = pair("number", -1, 1, "[x, y]; right and up are positive");

    let input = |name, description: &str, mut properties: Value, required: &[&str]| {
        properties["screenshot"] = json!({"type": "string", "enum": ["tv", "gamepad"], "description": "Also return this screen as it is after the input"});
        properties["screenshot_delay_ms"] = delay(
            DEFAULT_DELAY_MS,
            "Time between the input and the screenshot",
        );
        Tool {
            name,
            description: format!(
                "{description} samples_read is how often the program saw the input."
            ),
            effect: Effect::Disrupts,
            in_order: true,
            schema: arguments(properties, required),
            run: match name {
                "press_buttons" => {
                    |console, call, arguments| input_tool(console, call, arguments, press_steps)
                }
                "move_stick" => {
                    |console, call, arguments| input_tool(console, call, arguments, stick_steps)
                }
                "touch" => {
                    |console, call, arguments| input_tool(console, call, arguments, touch_steps)
                }
                _ => {
                    |console, call, arguments| input_tool(console, call, arguments, sequence_steps)
                }
            },
        }
    };

    vec![
        Tool {
            name: "screenshot",
            description: "See what is on the TV or the GamePad now, also while a program loads, behind the HOME Menu and after a crash. note says when it is not a fresh frame of the program. While the console changes programs, it shows its newest log lines on both screens. A gamepad image is always 854x480, so its pixels are touch positions. A TV image wider than 1280 pixels is returned at half size. save_to gets the size the program draws at.".into(),
            effect: Effect::Reads,
            in_order: true,
            schema: arguments(
                json!({
                    "screen": screen(),
                    "delay_ms": delay(0, "Wait this long first"),
                    "save_to": {"type": "string", "minLength": 1, "maxLength": 4096, "description": "New local PNG file; an existing one is not overwritten"}
                }),
                &["screen"],
            ),
            run: screenshot,
        },
        input(
            "press_buttons",
            "Press GamePad buttons together and release them. Games that read only a Wii Remote or Pro Controller do not see it.",
            json!({"buttons": buttons, "duration_ms": duration}),
            &["buttons"],
        ),
        input(
            "move_stick",
            "Hold one GamePad stick in a position, then let go.",
            json!({
                "stick": {"type": "string", "enum": ["left", "right"]},
                "x": {"type": "number", "minimum": -1, "maximum": 1, "description": "Right is positive"},
                "y": {"type": "number", "minimum": -1, "maximum": 1, "description": "Up is positive"},
                "duration_ms": duration
            }),
            &["stick", "x", "y"],
        ),
        input(
            "touch",
            "Tap the GamePad's touch screen, or drag in a straight line when to_x and to_y are given. Positions are pixels of the 854x480 GamePad screen from its top left, the same as in a gamepad screenshot.",
            json!({
                "x": {"type": "integer", "minimum": 0, "maximum": 853},
                "y": {"type": "integer", "minimum": 0, "maximum": 479},
                "to_x": {"type": "integer", "minimum": 0, "maximum": 853},
                "to_y": {"type": "integer", "minimum": 0, "maximum": 479},
                "duration_ms": duration
            }),
            &["x", "y"],
        ),
        input(
            "input_sequence",
            "Run timed input steps one after the other on the console, where network delay does not change their timing. A step holds everything it names for duration_ms; a step with only duration_ms waits. At most 60 seconds in total.",
            json!({"steps": {"type": "array", "minItems": 1, "maxItems": remote::MAX_STEPS, "items": arguments(
                json!({
                    "duration_ms": duration,
                    "buttons": buttons,
                    "left_stick": stick,
                    "right_stick": stick,
                    "touch": pair("integer", 0, 853, "[x, y] on the 854x480 GamePad screen")
                }),
                &["duration_ms"],
            )}}),
            &["steps"],
        ),
    ]
}

fn screenshot(console: &Console, call: &Call, arguments: &Value) -> Result<Output, String> {
    let delay = arguments["delay_ms"].as_u64().unwrap_or(0);
    let save_to = arguments["save_to"].as_str().map(Path::new);
    if let Some(path) = save_to.filter(|path| path.exists()) {
        return Err(format!("{} exists already", path.display()));
    }
    call.sleep(Duration::from_millis(delay))?;
    let shot = capture(console, call, arguments["screen"].as_str())?;
    if let Some(path) = save_to {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .and_then(|mut file| file.write_all(&shot.image.png()?))
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    let mut output = shown(&shot)?;
    output.details["screen"] = arguments["screen"].clone();
    if let Some(path) = save_to {
        output.details["saved_to"] = path.display().to_string().into();
    }
    Ok(output)
}

struct Shot {
    screen: Screen,
    image: Image,
    /// Why the program gave no frame, when it is what the display shows instead
    no_frame: Option<String>,
}

/// A frame of the program when it draws one, since that is never torn. Otherwise what the display shows, which
/// the agent can read while a program loads, behind the HOME Menu and after a crash.
fn capture(console: &Console, call: &Call, screen: Option<&str>) -> Result<Shot, String> {
    let screen = Screen::from_name(screen.unwrap_or_default()).unwrap_or(Screen::Tv);
    let frame = match console.remote_within(call, PLUGIN_PATIENCE) {
        Ok(mut remote) => remote.screenshot_within(screen, FRAME_WAIT),
        Err(NoRemote::Failed(error)) => Err(error),
        Err(NoRemote::Refused(reason)) => return Err(reason),
    };
    let no_frame = match frame {
        Ok(image) => {
            return Ok(Shot {
                screen,
                image,
                no_frame: None,
            });
        }
        Err(error) => error,
    };
    call.check()?;

    let mut agent = console.agent(call)?;
    let head = match agent.display_heads() {
        Ok(heads) => heads[screen as usize],
        // An older agent
        Err(protocol::Error::Agent(protocol::ErrorCode::UnknownType)) => {
            return Err(no_frame.to_string());
        }
        Err(error) => return Err(error.to_string()),
    };
    let picture = agent.picture(&head).map_err(|error| error.to_string())?;
    Ok(Shot {
        screen,
        image: Image {
            width: picture.width,
            height: picture.height,
            rgb: picture.rgb,
        },
        no_frame: Some(no_frame.to_string()),
    })
}

fn shown(shot: &Shot) -> Result<Output, String> {
    let image = &shot.image;
    let size = match shot.screen {
        Screen::GamePad => GAMEPAD_SIZE,
        Screen::Tv if image.width > MAX_WIDTH => (image.width / 2, image.height / 2),
        Screen::Tv => (image.width, image.height),
    };
    let resized = (size != (image.width, image.height)).then(|| image.resized(size.0, size.1));
    let small = resized.as_ref().unwrap_or(image);
    let mut details = json!({"width": small.width, "height": small.height});
    if resized.is_some() {
        details["full_width"] = image.width.into();
        details["full_height"] = image.height.into();
    }
    if let Some(reason) = &shot.no_frame {
        details["note"] = if image
            .rgb
            .as_chunks::<3>()
            .0
            .windows(2)
            .all(|two| two[0] == two[1])
        {
            "The screen is one plain colour, as while a program loads".into()
        } else {
            format!("This is what the screen shows, such as a loading screen, the HOME Menu, a crash screen or the program's last frame, because the program gave no new frame: {reason}").into()
        };
    }
    Ok(Output {
        details,
        png: Some(small.png().map_err(|error| format!("PNG: {error}"))?),
    })
}

fn input_tool(
    console: &Console,
    call: &Call,
    arguments: &Value,
    steps: ReadSteps,
) -> Result<Output, String> {
    let object = arguments.as_object().ok_or("arguments must be an object")?;
    let steps = steps(object)?;
    remote::check(&steps)?;
    let mut remote = console.remote(call)?;
    let result = remote
        .input(&steps)
        .map_err(|error| console.explain(call, error))?;
    drop(remote);
    let mut output = Output::from(json!({
        "duration_ms": steps.iter().map(|step| step.duration_ms).sum::<u32>(),
        "samples_read": result.samples
    }));

    if let Some(screen) = object.get("screenshot").and_then(Value::as_str) {
        let delay = object
            .get("screenshot_delay_ms")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_DELAY_MS);
        call.sleep(Duration::from_millis(delay))?;
        // The input itself worked, so a failure here is only a note
        match capture(console, call, Some(screen)) {
            Ok(shot) => {
                let shown = shown(&shot)?;
                output.png = shown.png;
                output.details["screenshot"] = shown.details;
            }
            Err(error) => {
                output.details["screenshot_error"] = error.into();
            }
        }
    }
    Ok(output)
}

fn press_steps(object: &Map<String, Value>) -> Result<Vec<Step>, String> {
    Ok(vec![Step {
        duration_ms: duration(object)?,
        buttons: buttons(&object["buttons"])?,
        ..Step::default()
    }])
}

fn stick_steps(object: &Map<String, Value>) -> Result<Vec<Step>, String> {
    let position = (number(&object["x"])?, number(&object["y"])?);
    let mut step = Step {
        duration_ms: duration(object)?,
        ..Step::default()
    };
    if object["stick"] == "left" {
        step.left_stick = position;
    } else {
        step.right_stick = position;
    }
    Ok(vec![step])
}

fn touch_steps(object: &Map<String, Value>) -> Result<Vec<Step>, String> {
    let from = (pixel(&object["x"])?, pixel(&object["y"])?);
    let duration_ms = duration(object)?;
    match (object.get("to_x"), object.get("to_y")) {
        (Some(x), Some(y)) => Ok(remote::drag(from, (pixel(x)?, pixel(y)?), duration_ms)),
        (None, None) => Ok(vec![Step {
            duration_ms,
            touch: Some(from),
            ..Step::default()
        }]),
        _ => Err("a drag needs both to_x and to_y".into()),
    }
}

fn sequence_steps(object: &Map<String, Value>) -> Result<Vec<Step>, String> {
    object["steps"]
        .as_array()
        .ok_or("steps must be an array")?
        .iter()
        .map(sequence_step)
        .collect()
}

fn sequence_step(step: &Value) -> Result<Step, String> {
    let object = step.as_object().ok_or("each step must be an object")?;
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
    use crate::programs::tests::{agent, console, fake, nobody, words};

    #[test]
    fn without_the_plugin_the_display_is_shown() {
        let displays = fake(|request| {
            Some(match request.kind {
                1 => (0x81, [words(&[0x0001_0000]), b"agent".to_vec()].concat()),
                0x1a => (
                    0x9a,
                    [
                        words(&[1, 0x0010_0002, 2, 0x5000_0000, 2, 2, 1]),
                        words(&[0, 0, 0, 0, 0, 0, 0]),
                    ]
                    .concat(),
                ),
                2 => (0x82, words(&[0, 0x0001_0203, 0x0004_0506])),
                _ => (0xff, words(&[1])),
            })
        });
        let console_with_displays = console(displays, nobody());
        let call = Call::default();
        let shot = capture(&console_with_displays, &call, Some("tv")).unwrap();
        let note = shown(&shot).unwrap().details["note"].to_string();
        assert!(note.contains("cannot connect"), "{note}");
        assert_eq!(shot.image.rgb, [1, 2, 3, 4, 5, 6]);
        let off = capture(&console_with_displays, &call, Some("gamepad"));
        assert!(off.err().unwrap().contains("off"));

        // An agent that cannot show the display leaves the plugin's reason
        let old = capture(&console(agent(0), nobody()), &call, Some("tv"));
        assert!(old.err().unwrap().contains("remote-control"));
    }

    fn steps(read: ReadSteps, arguments: Value) -> Vec<Step> {
        read(arguments.as_object().unwrap()).unwrap()
    }

    #[test]
    fn single_inputs_become_one_step() {
        let press = steps(press_steps, json!({"buttons": ["a", "zl"]}));
        assert_eq!((press[0].buttons, press[0].duration_ms), (0x8080, 100));
        let stick = json!({"stick": "right", "x": -1, "y": 0.5, "duration_ms": 700});
        let stick = steps(stick_steps, stick);
        assert_eq!(
            (stick[0].right_stick, stick[0].duration_ms),
            ((-1.0, 0.5), 700)
        );
        let tap = steps(touch_steps, json!({"x": 853, "y": 479}));
        assert_eq!(tap[0].touch, Some((853, 479)));
        assert_eq!((press.len(), stick.len(), tap.len()), (1, 1, 1));
    }

    #[test]
    fn a_touch_with_a_target_is_a_drag() {
        let drag = json!({"x": 0, "y": 0, "to_x": 100, "to_y": 50, "duration_ms": 200});
        let steps = steps(touch_steps, drag);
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
        let steps = steps(sequence_steps, sequence);
        assert_eq!(steps[0].buttons, 0x4000);
        assert_eq!(steps[0].left_stick, (0.0, 1.0));
        assert_eq!((steps[1].buttons, steps[1].touch), (0, None));
        assert_eq!(steps[2].touch, Some((10, 20)));
    }

    #[test]
    fn wrong_input_is_refused_before_connecting() {
        use crate::tools::Server;
        let server = Server::new(Some(Console::new("127.0.0.1:1")));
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
            (
                "input_sequence",
                json!({"steps": [{"duration_ms": 50, "touch": [1, 480]}]}),
            ),
            (
                "input_sequence",
                json!({"steps": [{"duration_ms": 40_000}, {"duration_ms": 30_000}]}),
            ),
        ] {
            let result = server
                .call(tool, Some(&arguments), &Call::default())
                .unwrap();
            let text = result["content"][0]["text"].as_str().unwrap();
            assert_eq!(result["isError"], true, "{tool} {arguments}");
            assert!(!text.contains("connect"), "{tool} {arguments}: {text}");
        }
    }

    #[test]
    fn frames_are_shown_at_the_size_that_helps() {
        let image = Image {
            width: 1920,
            height: 1080,
            rgb: vec![7; 1920 * 1080 * 3],
        };
        let mut shot = Shot {
            screen: Screen::Tv,
            image,
            no_frame: None,
        };
        let output = shown(&shot).unwrap();
        assert_eq!(output.details["width"], 960);
        assert_eq!(output.details["full_height"], 1080);
        // The width in the PNG header
        assert_eq!(output.png.unwrap()[16..20], 960u32.to_be_bytes());

        shot.screen = Screen::GamePad;
        let output = shown(&shot).unwrap();
        assert_eq!(output.details["width"], 854);
        assert_eq!(output.details["full_width"], 1920);
    }
}
