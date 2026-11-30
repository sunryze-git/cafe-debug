//! Per-core CPU use of the console, read from the agent once a second.

use std::time::{Duration, Instant};

use protocol::{CPU_CORES, CpuCoreTime, CpuMeter, CpuStatus};

/// How much history the graphs keep
pub const HISTORY: Duration = Duration::from_secs(60);
/// Samples further apart than this are drawn as a break
const GAP: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct CpuMonitor {
    running: bool,
    meter: CpuMeter,
    next_id: u64,
    pending: Option<u64>,
    samples: Vec<(Instant, [f32; CPU_CORES])>,
    message: Option<String>,
}

impl CpuMonitor {
    pub fn running(&self) -> bool {
        self.running
    }

    /// Why monitoring stopped, or what it is waiting for
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    pub fn latest(&self) -> Option<[f32; CPU_CORES]> {
        self.samples.last().map(|(_, busy)| *busy)
    }

    pub fn start(&mut self) {
        *self = Self {
            running: true,
            next_id: self.next_id,
            message: Some("Waiting for the second reading…".into()),
            ..Self::default()
        };
    }

    pub fn stop(&mut self, message: Option<String>) {
        self.running = false;
        self.pending = None;
        self.message = message;
    }

    /// The id of the next request, unless monitoring is off or a reply is still awaited
    pub fn next_request(&mut self) -> Option<u64> {
        if !self.running || self.pending.is_some() {
            return None;
        }
        self.next_id += 1;
        self.pending = Some(self.next_id);
        self.pending
    }

    pub fn accept(
        &mut self,
        id: u64,
        received: Instant,
        result: Result<[CpuCoreTime; CPU_CORES], String>,
    ) {
        if self.pending != Some(id) || !self.running {
            return;
        }

        self.pending = None;
        let times = match result {
            Ok(times) => times,
            Err(error) => return self.stop(Some(format!("CPU monitoring stopped: {error}"))),
        };

        if let Some((core, time)) = times
            .iter()
            .enumerate()
            .find(|(_, time)| time.status != CpuStatus::Ok)
        {
            let reason = match time.status {
                CpuStatus::NotFound => "the idle contexts were not found",
                CpuStatus::Unreadable => "the idle context is outside readable memory",
                CpuStatus::BadTag => "the memory is not an idle context",
                CpuStatus::Unstable => "the kernel kept changing the value",
                CpuStatus::Ok => unreachable!("filtered above"),
            };

            // Normal while an application starts or ends: keep asking, and measure afresh
            self.meter.sample(received, &times);
            self.message = Some(format!(
                "Core {core}'s idle time cannot be read ({reason}). This is normal while an application starts; the toolkit keeps trying."
            ));
            return;
        }

        if let Some(busy) = self.meter.sample(received, &times) {
            self.samples.push((received, busy));
            self.message = None;

            let oldest = received.checked_sub(HISTORY);
            self.samples
                .retain(|(at, _)| oldest.is_none_or(|oldest| *at >= oldest));
        }
    }

    /// One core's points for a graph: x is 0 at the oldest edge of the history and 1 at `now`
    pub fn series(&self, core: usize, now: Instant) -> Vec<Option<(f32, f32)>> {
        let mut points = Vec::new();
        let mut previous = None;

        for (at, busy) in &self.samples {
            let age = now.saturating_duration_since(*at);
            if age > HISTORY {
                continue;
            }

            if previous.is_some_and(|before: Instant| at.duration_since(before) > GAP) {
                points.push(None);
            }

            let x = 1. - age.as_secs_f32() / HISTORY.as_secs_f32();
            points.push(Some((x, busy[core] / 100.)));
            previous = Some(*at);
        }

        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::TIMEBASE_HZ;

    fn times(idle_seconds: [f64; 3]) -> [CpuCoreTime; CPU_CORES] {
        idle_seconds.map(|seconds| CpuCoreTime {
            status: CpuStatus::Ok,
            idle_ticks: (seconds * TIMEBASE_HZ) as u64,
            idle_started: 0,
        })
    }

    #[test]
    fn requests_are_one_at_a_time_and_replies_must_match() {
        let mut monitor = CpuMonitor::default();
        assert_eq!(monitor.next_request(), None);

        monitor.start();
        let id = monitor.next_request().unwrap();
        assert_eq!(monitor.next_request(), None);

        let at = Instant::now();
        monitor.accept(id + 1, at, Ok(times([1., 1., 1.])));
        assert_eq!(
            monitor.next_request(),
            None,
            "a stale reply must not clear the request"
        );

        monitor.accept(id, at, Ok(times([1., 1., 1.])));
        assert!(monitor.next_request().is_some());
    }

    #[test]
    fn readings_become_samples_after_the_second_reply() {
        let start = Instant::now();
        let mut monitor = CpuMonitor::default();
        monitor.start();

        let first = monitor.next_request().unwrap();
        monitor.accept(first, start, Ok(times([4., 4., 4.])));
        assert_eq!(monitor.latest(), None);

        let second = monitor.next_request().unwrap();
        monitor.accept(
            second,
            start + Duration::from_secs(1),
            Ok(times([4.5, 4., 4.9])),
        );

        let busy = monitor.latest().unwrap();
        assert!((busy[0] - 50.).abs() < 0.01 && (busy[1] - 100.).abs() < 0.01);
        assert!((busy[2] - 10.).abs() < 0.01);
        assert!(monitor.message().is_none());
        assert!(monitor.running());
    }

    #[test]
    fn an_unreadable_core_waits_and_resumes_while_a_failed_request_stops() {
        let start = Instant::now();
        let mut monitor = CpuMonitor::default();
        monitor.start();
        let id = monitor.next_request().unwrap();
        monitor.accept(id, start, Ok(times([1., 1., 1.])));

        // An application starting: the contexts are not there for a few readings
        let mut broken = times([0., 0., 0.]);
        broken[2].status = CpuStatus::BadTag;

        for second in 1..=3 {
            let id = monitor.next_request().unwrap();
            monitor.accept(id, start + Duration::from_secs(second), Ok(broken));
            assert!(monitor.running());
            assert!(monitor.message().unwrap().contains("Core 2"));
        }

        assert_eq!(monitor.latest(), None);

        // The first good reading is a new baseline, the second produces a value
        let id = monitor.next_request().unwrap();
        monitor.accept(
            id,
            start + Duration::from_secs(4),
            Ok(times([100., 100., 100.])),
        );
        assert_eq!(monitor.latest(), None);

        let id = monitor.next_request().unwrap();
        monitor.accept(
            id,
            start + Duration::from_secs(5),
            Ok(times([100.5, 100., 100.9])),
        );

        let busy = monitor.latest().unwrap();
        assert!((busy[0] - 50.).abs() < 0.01 && (busy[1] - 100.).abs() < 0.01);
        assert!(monitor.message().is_none());

        // A request that fails (lost connection, old agent) does stop it
        let id = monitor.next_request().unwrap();
        monitor.accept(id, start + Duration::from_secs(6), Err("timed out".into()));
        assert!(!monitor.running());
        assert!(monitor.message().unwrap().contains("timed out"));
        assert_eq!(monitor.next_request(), None);
    }

    #[test]
    fn graph_series_keep_gaps_and_drop_samples_older_than_the_history() {
        let start = Instant::now();
        let mut monitor = CpuMonitor::default();
        monitor.start();
        let mut idle = 0.;

        for second in [0u64, 1, 2, 3, 10, 11] {
            idle += 0.5;
            let id = monitor.next_request().unwrap();
            monitor.accept(
                id,
                start + Duration::from_secs(second),
                Ok(times([idle, idle, idle])),
            );
        }

        let now = start + Duration::from_secs(11);
        let series = monitor.series(0, now);
        // The gap between seconds 3 and 10 is drawn as a break
        let breaks = series.iter().filter(|point| point.is_none()).count();
        assert_eq!(breaks, 1);
        let last = series.last().unwrap().unwrap();
        assert_eq!(last.0, 1.);
        assert!(
            series
                .iter()
                .flatten()
                .all(|(x, y)| (0. ..=1.).contains(x) && (0. ..=1.).contains(y))
        );
        assert!(
            monitor
                .series(0, now + HISTORY + Duration::from_secs(1))
                .is_empty()
        );
    }
}
