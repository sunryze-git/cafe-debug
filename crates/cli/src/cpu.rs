use std::thread::sleep;
use std::time::{Duration, Instant};

use protocol::{Client, CpuMeter, CpuStatus, ErrorCode};

const INTERVAL: Duration = Duration::from_secs(1);

pub fn run(client: &mut Client, seconds: u32) -> Result<(), String> {
    let mut meter = CpuMeter::default();

    for step in 0..=seconds {
        let times = client.cpu_times().map_err(|error| match error {
            protocol::Error::Agent(ErrorCode::UnknownType) => {
                "cpu: this agent needs an updated toolkit MochaPayload".to_string()
            }
            error => format!("cpu: {error}"),
        })?;
        let at = Instant::now();

        if let Some(core) = times.iter().position(|core| core.status != CpuStatus::Ok) {
            // Normal while an application starts; the meter measures afresh afterwards
            meter.sample(at, &times);
            println!(
                "core {core} idle time unavailable ({:?}); waiting",
                times[core].status
            );
        }

        if let Some(busy) = meter.sample(at, &times) {
            println!(
                "core 0 {:5.1}%   core 1 {:5.1}%   core 2 {:5.1}%",
                busy[0], busy[1], busy[2]
            );
        }

        if step < seconds {
            sleep(INTERVAL);
        }
    }

    Ok(())
}
