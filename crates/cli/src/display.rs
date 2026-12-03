use protocol::{Client, DisplayTrace, TRACE_REGISTERS, TraceRecord};

/// The agent samples every 5 ms (`agent/screen.c`)
const STEP_MS: u32 = 5;

pub fn trace(client: &mut Client, arm: bool) -> Result<(), String> {
    let trace = client.display_trace(arm).map_err(|error| match error {
        protocol::Error::Agent(protocol::ErrorCode::UnknownType) => {
            "display trace: this agent needs an updated toolkit MochaPayload".to_string()
        }
        error => format!("display trace: {error}"),
    })?;
    if arm {
        println!("armed: the next title switch is recorded");
        return Ok(());
    }
    print!("{}", format_trace(&trace));
    Ok(())
}

fn format_trace(trace: &DisplayTrace) -> String {
    let mut text = String::new();
    if trace.revision_before != trace.revision_after {
        text.push_str("a new trace started while this one was read. Read it again\n");
    } else if trace.revision_before % 2 == 1 {
        text.push_str("recording. The trace is not complete yet\n");
    } else if trace.revision_before == 0 {
        text.push_str("no trace recorded since the agent started\n");
        return text;
    }
    for record in &trace.records {
        text.push_str(&format_record(record));
    }
    text
}

fn format_record(record: &TraceRecord) -> String {
    let ms = record.step * STEP_MS;
    format!(
        "+{}.{:03} s  after: {}\n  TV       {}\n  GamePad  {}\n",
        ms / 1000,
        ms % 1000,
        record.line,
        format_head(&record.heads[0]),
        format_head(&record.heads[1]),
    )
}

/// Enable, control, swap control, surface, pitch, X end << 16 | Y end
fn format_head(head: &[u32; TRACE_REGISTERS]) -> String {
    format!(
        "enable {:#x}  control {:#010x}  swap {:#x}  surface {:#010x}  pitch {}  {}x{}",
        head[0],
        head[1],
        head[2],
        head[3],
        head[4],
        head[5] >> 16,
        head[5] & 0xffff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(step: u32, line: &str) -> TraceRecord {
        TraceRecord {
            step,
            ring_offset: 0,
            heads: [
                [1, 0x0010_0002, 0, 0xf400_0000, 1280, 1280 << 16 | 720],
                [1, 0, 0, 0xf500_0000, 896, 854 << 16 | 480],
            ],
            line: line.into(),
        }
    }

    #[test]
    fn a_record_shows_its_time_line_and_both_heads() {
        let text = format_trace(&DisplayTrace {
            revision_before: 2,
            revision_after: 2,
            records: vec![record(203, "***PPC FAST CYCLE***")],
        });
        assert_eq!(
            text,
            "+1.015 s  after: ***PPC FAST CYCLE***\n\
             \x20 TV       enable 0x1  control 0x00100002  swap 0x0  surface 0xf4000000  pitch 1280  1280x720\n\
             \x20 GamePad  enable 0x1  control 0x00000000  swap 0x0  surface 0xf5000000  pitch 896  854x480\n"
        );
    }

    #[test]
    fn the_trace_state_is_named() {
        let trace = |before, after| DisplayTrace {
            revision_before: before,
            revision_after: after,
            records: Vec::new(),
        };
        assert!(format_trace(&trace(0, 0)).starts_with("no trace"));
        assert!(format_trace(&trace(3, 3)).starts_with("recording"));
        assert!(format_trace(&trace(2, 4)).starts_with("a new trace started"));
        assert!(format_trace(&trace(2, 2)).is_empty());
    }
}
