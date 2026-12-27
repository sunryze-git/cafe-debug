pub const MAX_STEPS: usize = 256;
pub const MIN_STEP_MS: u32 = 20;
pub const MAX_TOTAL_MS: u32 = 60_000;
pub const TOUCH_WIDTH: u16 = 854;
pub const TOUCH_HEIGHT: u16 = 480;
/// Long enough for a program that runs at 30 frames per second to see a press
pub const DEFAULT_MS: u32 = 100;
const DRAG_STEP_MS: u32 = 20;
const STEP_SIZE: usize = 24;

/// The names and VPAD bits of the buttons the plugin presses
pub const BUTTONS: [(&str, u32); 18] = [
    ("a", 0x8000),
    ("b", 0x4000),
    ("x", 0x2000),
    ("y", 0x1000),
    ("left", 0x0800),
    ("right", 0x0400),
    ("up", 0x0200),
    ("down", 0x0100),
    ("zl", 0x0080),
    ("zr", 0x0040),
    ("l", 0x0020),
    ("r", 0x0010),
    ("plus", 0x0008),
    ("minus", 0x0004),
    ("home", 0x0002),
    ("stick_l", 0x0004_0000),
    ("stick_r", 0x0002_0000),
    ("tv", 0x0001_0000),
];

/// What is held on the GamePad for a time. The default holds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Step {
    pub duration_ms: u32,
    pub buttons: u32,
    /// Right and up are positive, up to 1
    pub left_stick: (f32, f32),
    pub right_stick: (f32, f32),
    /// In GamePad pixels
    pub touch: Option<(u16, u16)>,
}

impl Step {
    pub(crate) fn encode(&self) -> [u8; STEP_SIZE] {
        let mut bytes = [0; STEP_SIZE];
        bytes[..4].copy_from_slice(&self.duration_ms.to_be_bytes());
        bytes[4..8].copy_from_slice(&self.buttons.to_be_bytes());
        let sticks = [
            self.left_stick.0,
            self.left_stick.1,
            self.right_stick.0,
            self.right_stick.1,
        ];
        for (slot, value) in bytes[8..16].as_chunks_mut::<2>().0.iter_mut().zip(sticks) {
            *slot = ((value * f32::from(i16::MAX)).round() as i16).to_be_bytes();
        }
        if let Some((x, y)) = self.touch {
            bytes[16..18].copy_from_slice(&x.to_be_bytes());
            bytes[18..20].copy_from_slice(&y.to_be_bytes());
            bytes[23] = 1;
        }
        bytes
    }
}

pub fn button(name: &str) -> Result<u32, String> {
    BUTTONS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, bit)| *bit)
        .ok_or_else(|| {
            let names: Vec<_> = BUTTONS.iter().map(|(name, _)| *name).collect();
            format!("unknown button `{name}`; use one of {}", names.join(", "))
        })
}

/// Whether the plugin accepts the steps
pub fn check(steps: &[Step]) -> Result<(), String> {
    if steps.is_empty() || steps.len() > MAX_STEPS {
        return Err(format!("give 1 to {MAX_STEPS} steps"));
    }

    let mut total = 0u32;
    for step in steps {
        if step.duration_ms < MIN_STEP_MS {
            return Err(format!("a step must last at least {MIN_STEP_MS} ms"));
        }

        total = total.saturating_add(step.duration_ms);
        let sticks = [step.left_stick, step.right_stick];
        if sticks
            .iter()
            .any(|(x, y)| !(-1.0..=1.0).contains(x) || !(-1.0..=1.0).contains(y))
        {
            return Err("a stick position must be from -1 to 1".into());
        }

        if step
            .touch
            .is_some_and(|(x, y)| x >= TOUCH_WIDTH || y >= TOUCH_HEIGHT)
        {
            return Err(format!(
                "a touch must be inside the GamePad's {TOUCH_WIDTH}x{TOUCH_HEIGHT} pixels"
            ));
        }
    }

    if total > MAX_TOTAL_MS {
        return Err(format!("input can last at most {MAX_TOTAL_MS} ms in total"));
    }
    Ok(())
}

/// A touch that moves in a straight line
pub fn drag(from: (u16, u16), to: (u16, u16), duration_ms: u32) -> Vec<Step> {
    let count = (duration_ms / DRAG_STEP_MS).clamp(2, MAX_STEPS as u32);
    let at = |from: u16, to: u16, index: u32| {
        let distance = i32::from(to) - i32::from(from);
        (i32::from(from) + distance * index as i32 / (count as i32 - 1)) as u16
    };
    (0..count)
        .map(|index| Step {
            duration_ms: (duration_ms / count).max(MIN_STEP_MS),
            touch: Some((at(from.0, to.0, index), at(from.1, to.1, index))),
            ..Step::default()
        })
        .collect()
}

/// `a+b:200`, `left=0,1:500`, `touch=427,240` or `wait:300`: what to hold, joined by `+`, and for how long
pub fn parse_step(text: &str) -> Result<Step, String> {
    let (parts, duration) = match text.split_once(':') {
        Some((parts, duration)) => (
            parts,
            duration
                .parse()
                .map_err(|_| format!("`{duration}` in `{text}` is not a time in ms"))?,
        ),
        None => (text, DEFAULT_MS),
    };

    let mut step = Step {
        duration_ms: duration,
        ..Step::default()
    };
    for part in parts.split('+') {
        match part.split_once('=') {
            Some(("left", position)) => step.left_stick = pair(position)?,
            Some(("right", position)) => step.right_stick = pair(position)?,
            Some(("touch", position)) => step.touch = Some(pair(position)?),
            Some((name, _)) => {
                return Err(format!(
                    "`{name}` takes no position; use left, right or touch"
                ));
            }
            None if part == "wait" => {}
            None => step.buttons |= button(part)?,
        }
    }
    Ok(step)
}

fn pair<T: std::str::FromStr>(text: &str) -> Result<(T, T), String> {
    text.split_once(',')
        .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
        .ok_or_else(|| format!("`{text}` is not a position like 1,0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_encodes_as_the_plugin_reads_it() {
        let step = Step {
            duration_ms: 0x102,
            buttons: 0x8001_0000,
            left_stick: (-1.0, 1.0),
            right_stick: (0.0, 0.5),
            touch: Some((853, 479)),
        };
        assert_eq!(
            step.encode(),
            [
                0, 0, 1, 2, 0x80, 1, 0, 0, 0x80, 1, 0x7f, 0xff, 0, 0, 0x40, 0, 3, 0x55, 1, 0xdf, 0,
                0, 0, 1
            ]
        );
        assert_eq!(Step::default().encode(), [0; STEP_SIZE]);
    }

    #[test]
    fn step_text_covers_buttons_sticks_touch_and_waits() {
        assert_eq!(
            parse_step("a+left=-1,0.5:200").unwrap(),
            Step {
                duration_ms: 200,
                buttons: 0x8000,
                left_stick: (-1.0, 0.5),
                ..Step::default()
            }
        );
        assert_eq!(parse_step("left").unwrap().buttons, 0x0800);
        assert_eq!(parse_step("touch=3,4").unwrap().touch, Some((3, 4)));
        assert_eq!(parse_step("wait:300").unwrap().buttons, 0);
        for wrong in ["", "a:", "q", "touch=1", "a=1,2", "touch=-1,2", "a+:100"] {
            assert!(parse_step(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn check_enforces_the_plugins_limits() {
        let step = Step {
            duration_ms: 100,
            ..Step::default()
        };
        assert!(check(&[step]).is_ok());
        assert!(check(&[]).is_err());
        assert!(check(&[step; MAX_STEPS + 1]).is_err());

        let wrong = [
            Step {
                duration_ms: 19,
                ..step
            },
            Step {
                duration_ms: 60_001,
                ..step
            },
            Step {
                left_stick: (1.1, 0.0),
                ..step
            },
            Step {
                right_stick: (0.0, f32::NAN),
                ..step
            },
            Step {
                touch: Some((854, 0)),
                ..step
            },
        ];
        for step in wrong {
            assert!(check(&[step]).is_err(), "{step:?}");
        }
    }

    #[test]
    fn a_drag_starts_and_ends_at_its_points() {
        for duration in [20, 100, 1000, 60_000] {
            let steps = drag((800, 10), (20, 400), duration);
            assert_eq!(steps[0].touch, Some((800, 10)));
            assert_eq!(steps.last().unwrap().touch, Some((20, 400)));
            assert!(check(&steps).is_ok(), "{duration}");
        }
    }
}
