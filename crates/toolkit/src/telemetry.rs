use std::collections::VecDeque;
use std::time::Instant;

use gpui::{Bounds, PathBuilder, canvas, div, fill, point, prelude::*, px, size};

use crate::theme;

pub const WINDOW_SECONDS: f32 = 120.;
const CAPACITY: usize = 61;

#[derive(Clone, Copy)]
pub struct Sample {
    pub at: Instant,
    pub bus_hz: Option<u32>,
    pub timer_hz: Option<u32>,
    pub fan_mode: Option<u32>,
    pub fan_power: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    BusClock,
    TimerClock,
    FanMode,
    FanPower,
}

impl Metric {
    pub fn title(self) -> &'static str {
        match self {
            Self::BusClock => "System bus clock (MHz)",
            Self::TimerClock => "Timer reference (MHz)",
            Self::FanMode => "Fan mode (control)",
            Self::FanPower => "Fan power (control)",
        }
    }
    fn value(self, sample: Sample) -> Option<f32> {
        match self {
            Self::BusClock => sample.bus_hz.map(|value| value as f32 / 1_000_000.),
            Self::TimerClock => sample.timer_hz.map(|value| value as f32 / 1_000_000.),
            Self::FanMode => sample
                .fan_mode
                .filter(|value| *value <= 1)
                .map(|value| value as f32),
            Self::FanPower => sample
                .fan_power
                .filter(|value| *value <= 1)
                .map(|value| value as f32),
        }
    }
    fn binary(self) -> bool {
        matches!(self, Self::FanMode | Self::FanPower)
    }
}

#[derive(Default)]
pub struct History {
    samples: VecDeque<Sample>,
}

impl History {
    pub fn clear(&mut self) {
        self.samples.clear();
    }
    pub fn push(&mut self, sample: Sample) {
        while self.samples.len() >= CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
    }
    pub fn latest(&self) -> Option<Sample> {
        self.samples.back().copied()
    }
    pub fn len(&self) -> usize {
        self.samples.len()
    }
    fn span(&self, now: Instant) -> f32 {
        self.samples
            .front()
            .map(|sample| now.saturating_duration_since(sample.at).as_secs_f32())
            .unwrap_or(10.)
            .clamp(10., WINDOW_SECONDS)
    }
    fn segments(&self, metric: Metric, now: Instant) -> Vec<Vec<(f32, f32)>> {
        let span = self.span(now);
        let mut segments = Vec::new();
        let mut current = Vec::new();
        let mut previous = None;

        for sample in &self.samples {
            let age = now.saturating_duration_since(sample.at).as_secs_f32();
            if age > WINDOW_SECONDS {
                continue;
            }

            if let Some(value) = metric.value(*sample) {
                if previous.is_some_and(|at| {
                    sample.at.saturating_duration_since(at) > std::time::Duration::from_secs(10)
                }) && !current.is_empty()
                {
                    segments.push(std::mem::take(&mut current));
                }
                current.push((1. - age / span, value));
            } else if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }

            previous = Some(sample.at);
        }

        if !current.is_empty() {
            segments.push(current);
        }

        segments
    }
    pub fn chart(&self, metric: Metric, now: Instant) -> impl IntoElement {
        let segments = self.segments(metric, now);
        let span = self.span(now);
        let start_label = if span >= WINDOW_SECONDS {
            "2 min ago".into()
        } else {
            format!("{span:.0} s ago")
        };

        let maximum = if metric.binary() {
            1.
        } else {
            segments
                .iter()
                .flatten()
                .map(|(_, value)| *value)
                .fold(0_f32, f32::max)
                .mul_add(1.1, 0.)
                .max(1.)
        };

        let top_label = if metric.binary() {
            "High / on".to_string()
        } else {
            format!("{maximum:.3}")
        };

        let bottom_label = if metric.binary() { "Low / off" } else { "0" };
        let binary = metric.binary();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(div().text_color(theme::heading()).child(metric.title()))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_2()
                    .child(
                        div()
                            .w(px(68.))
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .text_color(theme::muted())
                            .text_size(px(theme::SMALL_SIZE))
                            .child(top_label)
                            .child(bottom_label),
                    )
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                let width = f32::from(bounds.size.width).max(1.);
                                let height = (f32::from(bounds.size.height) - 8.).max(1.);
                                let origin = point(bounds.left(), bounds.top() + px(4.));

                                for fraction in [0., 0.5, 1.] {
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(origin.x, origin.y + px(height * fraction)),
                                            size(px(width), px(1.)),
                                        ),
                                        theme::panel_hover(),
                                    ));
                                }

                                for segment in &segments {
                                    let mut path = PathBuilder::stroke(px(2.));
                                    let mut previous_y = None;

                                    for (index, (x, value)) in segment.iter().enumerate() {
                                        let position = point(
                                            origin.x + px(width * x),
                                            origin.y + px(height * (1. - value / maximum)),
                                        );

                                        if index == 0 {
                                            path.move_to(position);
                                        } else {
                                            if binary {
                                                path.line_to(point(
                                                    position.x,
                                                    previous_y.unwrap(),
                                                ));
                                            }
                                            path.line_to(position);
                                        }

                                        previous_y = Some(position.y);
                                    }

                                    if segment.len() > 1 {
                                        if let Ok(path) = path.build() {
                                            window.paint_path(path, theme::heading());
                                        }
                                    }

                                    if let Some((x, value)) = segment.last() {
                                        let marker = point(
                                            origin.x + px(width * x) - px(3.),
                                            origin.y + px(height * (1. - value / maximum)) - px(3.),
                                        );
                                        window.paint_quad(
                                            fill(
                                                Bounds::new(marker, size(px(6.), px(6.))),
                                                theme::heading(),
                                            )
                                            .corner_radii(px(3.)),
                                        );
                                    }
                                }
                            },
                        )
                        .flex_1()
                        .min_h(px(80.)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_color(theme::muted())
                    .text_size(px(theme::SMALL_SIZE))
                    .child(start_label)
                    .child("now"),
            )
    }
}

pub fn word(bytes: &[u8], offset: usize) -> Option<u32> {
    bytes
        .get(offset..offset.checked_add(4)?)
        .map(|word| u32::from_be_bytes(word.try_into().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    fn sample(at: Instant, value: Option<u32>) -> Sample {
        Sample {
            at,
            bus_hz: value,
            timer_hz: None,
            fan_mode: None,
            fan_power: None,
        }
    }
    #[test]
    fn graph_breaks_at_missing_data_and_uses_elapsed_time() {
        let now = Instant::now();
        let mut history = History::default();

        for (seconds, value) in [
            (100, Some(200_000_000)),
            (90, None),
            (10, Some(250_000_000)),
            (0, Some(240_000_000)),
        ] {
            history.push(sample(now - Duration::from_secs(seconds), value));
        }

        let segments = history.segments(Metric::BusClock, now);
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].len(), 1);
        assert_eq!(segments[1], vec![(0.9, 250.), (1., 240.)]);
    }
    #[test]
    fn graph_bounds_history_and_discards_old_samples() {
        let now = Instant::now();
        let mut history = History::default();

        for seconds in (0..100).rev() {
            history.push(sample(now - Duration::from_secs(seconds), Some(1)));
        }

        assert_eq!(history.len(), CAPACITY);
        assert!(
            history
                .segments(Metric::BusClock, now + Duration::from_secs(121))
                .is_empty()
        );

        history.clear();
        assert_eq!(history.len(), 0);
    }
    #[test]
    fn fan_values_remain_binary_and_words_are_big_endian() {
        let mut value = sample(Instant::now(), None);
        value.fan_mode = Some(2);
        assert_eq!(Metric::FanMode.value(value), None);
        value.fan_mode = Some(1);
        assert_eq!(Metric::FanMode.value(value), Some(1.));

        assert_eq!(word(&[0x0e, 0xd1, 0xb7, 0x68], 0), Some(248_625_000));
        assert_eq!(word(&[0; 3], 0), None);
    }
}
