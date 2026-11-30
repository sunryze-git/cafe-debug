use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Capture {
    pub schema: u32,
    pub program: String,
    pub tick_hz: u64,
    #[serde(default)]
    pub dropped_events: u64,
    pub threads: Vec<Thread>,
    pub frames: Vec<Frame>,
    pub zones: Vec<Zone>,
    #[serde(default)]
    pub resources: Vec<ResourceSample>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ResourceSample {
    pub at: u64,
    pub cpu_percent: Option<[f32; 3]>,
    pub mem1_used: u64,
    pub mem1_total: u64,
    pub mem2_used: u64,
    pub mem2_total: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Thread {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Frame {
    pub id: u32,
    pub start: u64,
    pub end: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Zone {
    pub thread_id: u32,
    pub name: String,
    pub start: u64,
    pub end: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ZoneStat {
    pub name: String,
    pub calls: usize,
    pub total_ms: f64,
    pub average_ms: f64,
    pub max_ms: f64,
}

impl Capture {
    pub fn parse(json: &str) -> Result<Self, String> {
        let capture: Self = serde_json::from_str(json).map_err(|error| error.to_string())?;
        capture.validate()?;
        Ok(capture)
    }

    fn validate(&self) -> Result<(), String> {
        if self.schema != 1 {
            return Err(format!("Unsupported capture schema {}", self.schema));
        }

        if !(1..=1_000_000_000_000).contains(&self.tick_hz) {
            return Err("Tick frequency must be between 1 and 1,000,000,000,000 Hz".into());
        }

        validate_name("Program", &self.program)?;

        if self.threads.len() > 256 {
            return Err("Capture has more than 256 threads".into());
        }

        if self.frames.is_empty() {
            return Err("Capture must contain at least one frame".into());
        }

        if self.frames.len() > 5_000 {
            return Err("Capture has more than 5,000 frames".into());
        }

        if self.zones.len() > 20_000 {
            return Err("Capture has more than 20,000 zones".into());
        }

        if self.resources.len() > 5_000 {
            return Err("Capture has more than 5,000 resource samples".into());
        }

        let mut thread_ids = HashSet::with_capacity(self.threads.len());

        for thread in &self.threads {
            if !thread_ids.insert(thread.id) {
                return Err(format!("Duplicate thread id {}", thread.id));
            }
            validate_name("Thread", &thread.name)?;
        }

        let mut frame_ids = HashSet::with_capacity(self.frames.len());
        let mut previous_end = None;

        for frame in &self.frames {
            if !frame_ids.insert(frame.id) {
                return Err(format!("Duplicate frame id {}", frame.id));
            }

            if frame.end <= frame.start {
                return Err(format!("Frame {} has an invalid time range", frame.id));
            }

            if previous_end.is_some_and(|end| frame.start < end) {
                return Err("Frames must be ordered and must not overlap".into());
            }

            previous_end = Some(frame.end);
        }

        let capture_start = self.frames.first().expect("nonempty frames").start;
        let capture_end = self.frames.last().expect("nonempty frames").end;
        let mut previous_resource_at = None;

        for sample in &self.resources {
            if previous_resource_at.is_some_and(|at| sample.at <= at) {
                return Err("Resource samples must be ordered with unique timestamps".into());
            }

            previous_resource_at = Some(sample.at);

            if sample.at > capture_end {
                return Err("A resource sample comes after the last captured frame".into());
            }

            if let Some(cpu) = sample.cpu_percent {
                if cpu
                    .iter()
                    .any(|value| !value.is_finite() || !(0. ..=100.).contains(value))
                {
                    return Err("CPU utilization must be a number from 0 to 100 percent".into());
                }
            }

            if sample.mem1_total == 0 || sample.mem1_used > sample.mem1_total {
                return Err("MEM1 total must be above zero and at least the amount used".into());
            }

            if sample.mem2_total == 0 || sample.mem2_used > sample.mem2_total {
                return Err("MEM2 total must be above zero and at least the amount used".into());
            }
        }

        for zone in &self.zones {
            if !thread_ids.contains(&zone.thread_id) {
                return Err(format!("Zone references unknown thread {}", zone.thread_id));
            }

            validate_name("Zone", &zone.name)?;

            if zone.end <= zone.start {
                return Err(format!("Zone '{}' has an invalid time range", zone.name));
            }

            if zone.start < capture_start || zone.end > capture_end {
                return Err(format!(
                    "Zone '{}' falls outside the captured frames",
                    zone.name
                ));
            }
        }

        Ok(())
    }

    pub fn demo() -> Self {
        const TICK_HZ: u64 = 1_000_000;

        let threads = vec![
            Thread {
                id: 1,
                name: "Main thread".into(),
            },
            Thread {
                id: 2,
                name: "Render worker".into(),
            },
            Thread {
                id: 3,
                name: "Audio thread".into(),
            },
        ];

        let mut frames = Vec::with_capacity(180);
        let mut zones = Vec::with_capacity(180 * 5);
        let mut resources = Vec::with_capacity(240);
        let mut cursor = 60 * TICK_HZ;

        for index in 0..180u32 {
            let frame_ticks = match index {
                47 => 34_000,
                113 => 42_000,
                _ if index % 61 == 0 => 22_000,
                _ => 16_667,
            };

            let start = cursor;
            let end = start + frame_ticks;
            frames.push(Frame {
                id: index,
                start,
                end,
            });

            let update_end = start + frame_ticks * 3 / 10;
            let submit_start = update_end;
            let submit_end = start + frame_ticks * 7 / 10;
            zones.push(Zone {
                thread_id: 1,
                name: "Frame update".into(),
                start,
                end: update_end,
            });

            zones.push(Zone {
                thread_id: 1,
                name: "Physics".into(),
                start: start + frame_ticks / 20,
                end: start + frame_ticks / 5,
            });

            zones.push(Zone {
                thread_id: 1,
                name: "Render setup".into(),
                start: submit_start,
                end: submit_end,
            });

            zones.push(Zone {
                thread_id: 2,
                name: "Build draw list".into(),
                start: start + frame_ticks / 10,
                end: start + frame_ticks * 55 / 100,
            });

            zones.push(Zone {
                thread_id: 3,
                name: "Audio mix".into(),
                start: start + frame_ticks / 20,
                end: start + frame_ticks / 5,
            });

            cursor = end;
        }

        for index in 0..240u32 {
            let phase = index as f32 / 11.;
            let load = 56. + phase.sin() * 17. + (phase * 2.7).cos() * 8.;
            resources.push(ResourceSample {
                at: cursor - u64::from(239 - index) * TICK_HZ / 4,
                cpu_percent: Some([
                    load,
                    35. + (phase * 0.7).sin() * 16.,
                    18. + (phase * 1.9).cos() * 9.,
                ]),
                mem1_used: 25_800_000 + u64::from((index / 40) % 3) * 180_000,
                mem1_total: 32_000_000,
                mem2_used: 82_000_000 + u64::from(index / 12) * 420_000,
                mem2_total: 128_000_000,
            });
        }

        Self {
            schema: 1,
            program: "Synthetic performance demo".into(),
            tick_hz: TICK_HZ,
            dropped_events: 0,
            threads,
            frames,
            zones,
            resources,
        }
    }

    pub fn milliseconds(&self, ticks: u64) -> f64 {
        ticks as f64 * 1_000. / self.tick_hz as f64
    }

    pub fn duration_ms(&self) -> f64 {
        match (self.frames.first(), self.frames.last()) {
            (Some(first), Some(last)) => self.milliseconds(last.end - first.start),
            _ => 0.,
        }
    }

    pub fn frame_ms(&self, frame: &Frame) -> f64 {
        self.milliseconds(frame.end - frame.start)
    }

    pub fn p95_frame_ms(&self) -> f64 {
        let mut frame_times: Vec<_> = self
            .frames
            .iter()
            .map(|frame| self.frame_ms(frame))
            .collect();
        if frame_times.is_empty() {
            return 0.;
        }

        frame_times.sort_by(f64::total_cmp);
        let index = (frame_times.len() * 95).div_ceil(100).saturating_sub(1);
        frame_times[index]
    }

    pub fn average_frame_ms(&self) -> f64 {
        if self.frames.is_empty() {
            return 0.;
        }

        self.frames
            .iter()
            .map(|frame| self.frame_ms(frame))
            .sum::<f64>()
            / self.frames.len() as f64
    }

    pub fn zone_stats(&self) -> Vec<ZoneStat> {
        let mut grouped: HashMap<&str, (usize, f64, f64)> = HashMap::new();

        for zone in &self.zones {
            let duration = self.milliseconds(zone.end - zone.start);
            let entry = grouped.entry(zone.name.as_str()).or_insert((0, 0., 0.));
            entry.0 += 1;
            entry.1 += duration;
            entry.2 = entry.2.max(duration);
        }

        let mut stats: Vec<_> = grouped
            .into_iter()
            .map(|(name, (calls, total_ms, max_ms))| ZoneStat {
                name: name.to_string(),
                calls,
                total_ms,
                average_ms: total_ms / calls as f64,
                max_ms,
            })
            .collect();
        stats.sort_by(|left, right| {
            right
                .total_ms
                .total_cmp(&left.total_ms)
                .then_with(|| left.name.cmp(&right.name))
        });

        stats
    }
}

fn validate_name(kind: &str, name: &str) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(format!("{kind} name cannot be empty"));
    }

    if name.chars().count() > 128 {
        return Err(format!("{kind} name cannot exceed 128 characters"));
    }

    if name.chars().any(char::is_control) {
        return Err(format!("{kind} name cannot contain control characters"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_json() -> String {
        r#"{
            "schema":1,
            "program":"Example",
            "tick_hz":1000000,
            "threads":[{"id":1,"name":"Main"}],
            "frames":[{"id":0,"start":0,"end":20000}],
            "zones":[
                {"thread_id":1,"name":"Outer","start":0,"end":10000},
                {"thread_id":1,"name":"Inner","start":2000,"end":5000}
            ]
        }"#
        .into()
    }

    #[test]
    fn parses_schema_one_capture() {
        let capture = Capture::parse(&valid_json()).unwrap();
        assert_eq!(capture.program, "Example");
        assert_eq!(capture.duration_ms(), 20.);
        assert_eq!(capture.average_frame_ms(), 20.);
        assert!(capture.resources.is_empty());
    }

    #[test]
    fn validates_resource_samples_and_round_trips_them() {
        let mut capture = Capture::demo();
        let json = serde_json::to_string(&capture).unwrap();
        assert_eq!(Capture::parse(&json).unwrap().resources.len(), 240);

        capture.resources[1].at = capture.resources[0].at;
        assert!(
            capture
                .validate()
                .unwrap_err()
                .contains("unique timestamps")
        );
        capture.resources[1].at = capture.resources[0].at + 1;
        capture.resources[0].mem1_used = capture.resources[0].mem1_total + 1;
        assert!(capture.validate().unwrap_err().contains("MEM1 total"));
        capture.resources[0].mem1_used = capture.resources[0].mem1_total;
        capture.resources[0].cpu_percent = Some([0., f32::NAN, 50.]);
        assert!(capture.validate().unwrap_err().contains("CPU utilization"));
    }

    #[test]
    fn rejects_invalid_schema_frequency_and_thread_reference() {
        for (needle, replacement) in [
            ("\"schema\":1", "\"schema\":2"),
            ("\"tick_hz\":1000000", "\"tick_hz\":0"),
            ("\"thread_id\":1", "\"thread_id\":99"),
        ] {
            let json = valid_json().replacen(needle, replacement, 1);
            assert!(Capture::parse(&json).is_err(), "accepted {replacement}");
        }
    }

    #[test]
    fn rejects_oversized_collections_and_missing_frames() {
        let mut capture = Capture::demo();
        capture.threads.resize_with(257, || Thread {
            id: 1000,
            name: "extra".into(),
        });

        assert!(capture.validate().unwrap_err().contains("256 threads"));

        let mut capture = Capture::demo();
        capture.frames.resize_with(5_001, || Frame {
            id: 10_000,
            start: 0,
            end: 1,
        });

        assert!(capture.validate().unwrap_err().contains("5,000 frames"));

        let mut capture = Capture::demo();
        capture.frames.clear();
        assert!(
            capture
                .validate()
                .unwrap_err()
                .contains("at least one frame")
        );

        let mut capture = Capture::demo();
        capture.zones.resize_with(20_001, || Zone {
            thread_id: 1,
            name: "extra".into(),
            start: 0,
            end: 1,
        });

        assert!(capture.validate().unwrap_err().contains("20,000 zones"));
    }

    #[test]
    fn percentile_and_tick_deltas_preserve_large_source_timestamps() {
        let mut capture = Capture::parse(&valid_json()).unwrap();
        capture.zones.clear();
        capture.frames.clear();
        let mut cursor = u64::MAX - 1_000_000;

        for duration in 1..=20_u64 {
            capture.frames.push(Frame {
                id: duration as u32,
                start: cursor,
                end: cursor + duration * 1_000,
            });
            cursor += duration * 1_000;
        }

        let parsed = Capture::parse(&serde_json::to_string(&capture).unwrap()).unwrap();
        assert_eq!(parsed.p95_frame_ms(), 19.);
        assert_eq!(parsed.average_frame_ms(), 10.5);
        assert_eq!(parsed.duration_ms(), 210.);
    }

    #[test]
    fn rejects_broken_ranges_duplicate_ids_and_names() {
        for update in 0..5 {
            let mut capture = Capture::demo();

            match update {
                0 => capture.frames[0].end = capture.frames[0].start,
                1 => capture.frames[1].start = capture.frames[0].start,
                2 => capture.threads[1].id = capture.threads[0].id,
                3 => capture.zones[0].end = u64::MAX,
                _ => capture.program = "bad\nname".into(),
            }

            assert!(Capture::parse(&serde_json::to_string(&capture).unwrap()).is_err());
        }
    }

    #[test]
    fn aggregates_zone_elapsed_time_inclusively_and_computes_p95() {
        let capture = Capture::demo();
        let stats = capture.zone_stats();
        let update = stats
            .iter()
            .find(|stat| stat.name == "Frame update")
            .unwrap();
        assert_eq!(update.calls, 180);
        assert!(update.total_ms > update.average_ms);
        assert_eq!(capture.p95_frame_ms(), 16.667);
        assert!(capture.p95_frame_ms() < 22.);

        let capture = Capture::parse(&valid_json()).unwrap();
        let stats = capture.zone_stats();
        assert_eq!(stats[0].name, "Outer");
        assert_eq!(stats[0].total_ms, 10.);
        assert_eq!(stats[1].total_ms, 3.);
        assert_eq!(stats[0].total_ms + stats[1].total_ms, 13.);
    }
}
