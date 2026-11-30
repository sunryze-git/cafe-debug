use std::time::{Duration, Instant};

use crate::message::{CPU_CORES, CpuCoreTime, CpuStatus};

/// The PowerPC timebase: the bus clock (248.625 MHz) divided by four
pub const TIMEBASE_HZ: f64 = 62_156_250.;
/// Readings closer than this are ignored; the host clock cannot time them well enough
const MIN_INTERVAL: Duration = Duration::from_millis(50);
/// Readings further apart restart the measurement
const MAX_INTERVAL: Duration = Duration::from_secs(10);
/// Idle time cannot exceed wall time; this much is allowed for the host clock's error
const IDLE_SLACK: f64 = 1.02;

/// Per-core CPU use from successive idle-time readings
///
/// The agent has no PowerPC clock, so elapsed time comes from the host's clock at the replies;
/// readings a second or more apart keep that error near one percent.
#[derive(Debug, Default)]
pub struct CpuMeter {
    last: Option<(Instant, [CpuCoreTime; CPU_CORES])>,
    idle_seen: bool,
}

impl CpuMeter {
    /// The busy percentage of each core since the previous accepted reading
    ///
    /// None for the first reading, readings too close together, and whenever a reading is not
    /// credible: an unreadable core, idle time running backwards or exceeding elapsed time, or a
    /// source that has never shown any idle time. After a not-credible reading the measurement
    /// restarts from it.
    pub fn sample(&mut self, at: Instant, times: &[CpuCoreTime; CPU_CORES]) -> Option<[f32; 3]> {
        if times.iter().any(|core| core.status != CpuStatus::Ok) {
            self.last = None;
            return None;
        }

        self.idle_seen |= times.iter().any(|core| core.idle_ticks != 0);

        let Some((then, before)) = self.last else {
            self.last = Some((at, *times));
            return None;
        };

        let elapsed = at.checked_duration_since(then)?;
        if elapsed < MIN_INTERVAL {
            return None;
        }

        self.last = Some((at, *times));

        if elapsed > MAX_INTERVAL {
            return None;
        }

        let elapsed_ticks = elapsed.as_secs_f64() * TIMEBASE_HZ;
        let mut busy = [0f32; CPU_CORES];
        for (core, value) in busy.iter_mut().enumerate() {
            let idle = times[core]
                .idle_ticks
                .checked_sub(before[core].idle_ticks)? as f64;
            if idle > elapsed_ticks * IDLE_SLACK {
                return None;
            }

            *value = (100. * (1. - idle / elapsed_ticks)).clamp(0., 100.) as f32;
        }

        self.idle_seen.then_some(busy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(idle: [u64; 3]) -> [CpuCoreTime; 3] {
        idle.map(|idle_ticks| CpuCoreTime {
            status: CpuStatus::Ok,
            idle_ticks,
            idle_started: 0,
        })
    }

    fn ticks(seconds: f64) -> u64 {
        (seconds * TIMEBASE_HZ) as u64
    }

    #[test]
    fn busy_share_is_one_minus_idle_share() {
        let start = Instant::now();
        let mut meter = CpuMeter::default();

        assert_eq!(meter.sample(start, &times([ticks(5.), 0, ticks(8.)])), None);
        let at = start + Duration::from_secs(1);
        let busy = meter
            .sample(at, &times([ticks(5.5), ticks(0.), ticks(8.9)]))
            .unwrap();
        assert!((busy[0] - 50.).abs() < 0.01 && (busy[1] - 100.).abs() < 0.01);
        assert!((busy[2] - 10.).abs() < 0.01);
    }

    #[test]
    fn close_readings_keep_the_baseline() {
        let start = Instant::now();
        let mut meter = CpuMeter::default();
        meter.sample(start, &times([ticks(1.), 0, 0]));
        let soon = start + Duration::from_millis(10);

        assert_eq!(meter.sample(soon, &times([ticks(1.01), 0, 0])), None);
        let later = start + Duration::from_secs(1);
        let busy = meter.sample(later, &times([ticks(1.25), 0, 0])).unwrap();

        assert!((busy[0] - 75.).abs() < 0.01);
    }

    #[test]
    fn implausible_readings_restart_the_measurement() {
        let start = Instant::now();
        let second = |seconds| start + Duration::from_secs(seconds);
        let mut meter = CpuMeter::default();
        meter.sample(start, &times([ticks(5.), ticks(5.), ticks(5.)]));

        // Idle time running backwards on one core
        assert_eq!(
            meter.sample(second(1), &times([ticks(5.5), ticks(4.), ticks(5.5)])),
            None
        );

        // More idle time than wall time passed
        assert_eq!(
            meter.sample(second(2), &times([ticks(6.), ticks(6.), ticks(7.)])),
            None
        );

        // The next reading is measured from the restarted baseline
        let busy = meter
            .sample(second(3), &times([ticks(6.5), ticks(7.), ticks(7.5)]))
            .unwrap();
        assert!((busy[0] - 50.).abs() < 0.01 && busy[1].abs() < 0.01);

        // A gap longer than ten seconds restarts as well
        assert_eq!(
            meter.sample(second(30), &times([ticks(30.), ticks(30.), ticks(30.)])),
            None
        );

        assert!(
            meter
                .sample(second(31), &times([ticks(30.5), ticks(31.), ticks(30.5)]))
                .is_some()
        );
        // Rounding noise just above 100% idle is clamped, not rejected
        let busy = meter
            .sample(second(32), &times([ticks(31.51), ticks(32.), ticks(31.5)]))
            .unwrap();
        assert_eq!(busy[0], 0.);
    }

    #[test]
    fn an_unreadable_core_or_a_source_without_idle_time_reports_nothing() {
        let start = Instant::now();
        let mut meter = CpuMeter::default();
        let mut broken = times([ticks(1.), ticks(1.), ticks(1.)]);
        broken[1] = CpuCoreTime {
            status: CpuStatus::BadTag,
            idle_ticks: 0,
            idle_started: 0,
        };

        assert_eq!(meter.sample(start, &broken), None);
        assert_eq!(meter.sample(start + Duration::from_secs(1), &broken), None);

        // Unmapped memory would read as zero idle time, which looks like 100% busy
        let mut zeros = CpuMeter::default();

        assert_eq!(zeros.sample(start, &times([0; 3])), None);
        assert_eq!(
            zeros.sample(start + Duration::from_secs(1), &times([0; 3])),
            None
        );
        assert!(
            zeros
                .sample(start + Duration::from_secs(2), &times([0, ticks(1.), 0]))
                .is_some()
        );
    }
}
