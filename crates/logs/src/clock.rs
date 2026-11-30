//! The time of day a line was written, from the console's uptime and the times lines were received

use crate::time::{Time, Uptime};

/// An uptime this much lower than the last one means the clock started over
const RESTART_MARGIN_MILLIS: u32 = 5_000;

/// One clock: the PowerPC's or the IOSU's
#[derive(Debug, Default, Clone)]
struct Clock {
    last_millis: Option<u32>,
    /// Seconds of the day at uptime 0. Receive times only come late, so the lowest one seen since the clock
    /// started is the closest.
    offset: i64,
}

impl Clock {
    fn wall(&mut self, uptime: Uptime, receive: Time) -> Time {
        let candidate = i64::from(receive.seconds()) - i64::from(uptime.seconds());
        let restarted = self
            .last_millis
            .is_some_and(|last| uptime.millis + RESTART_MARGIN_MILLIS < last);
        if self.last_millis.is_none() || restarted || candidate < self.offset {
            self.offset = candidate;
        }

        self.last_millis = Some(uptime.millis);
        Time::from_seconds(self.offset + i64::from(uptime.seconds()))
    }
}

/// A clock for each of the two processors, each with its own uptime
#[derive(Debug, Default, Clone)]
pub struct Clocks {
    powerpc: Clock,
    iosu: Clock,
}

impl Clocks {
    /// The wall time of a line written at `uptime` and received at `receive`; a console restart, which the
    /// uptime going back shows, starts the mapping again
    pub fn wall(&mut self, uptime: Uptime, receive: Time) -> Time {
        let clock = if uptime.powerpc {
            &mut self.powerpc
        } else {
            &mut self.iosu
        };
        clock.wall(uptime, receive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(hours: u32, minutes: u32, seconds: u32) -> Time {
        Time::from_seconds(i64::from(hours * 3600 + minutes * 60 + seconds))
    }

    fn powerpc(seconds: u32) -> Uptime {
        Uptime {
            millis: seconds * 1000,
            powerpc: true,
        }
    }

    fn iosu(seconds: u32) -> Uptime {
        Uptime {
            millis: seconds * 1000,
            powerpc: false,
        }
    }

    #[test]
    fn the_first_line_maps_the_uptime_to_its_receive_time() {
        let mut clocks = Clocks::default();
        assert_eq!(clocks.wall(powerpc(60), at(10, 0, 0)), at(10, 0, 0));
        assert_eq!(clocks.wall(powerpc(90), at(10, 0, 30)), at(10, 0, 30));
    }

    #[test]
    fn lines_received_in_a_burst_keep_the_time_they_were_written() {
        let mut clocks = Clocks::default();
        clocks.wall(powerpc(60), at(10, 0, 0));
        assert_eq!(clocks.wall(powerpc(100), at(10, 0, 40)), at(10, 0, 40));
        // received late, written at 10:00:05
        let mut late = Clocks::default();
        late.wall(powerpc(60), at(10, 0, 0));
        assert_eq!(late.wall(powerpc(65), at(10, 1, 0)), at(10, 0, 5));
    }

    #[test]
    fn a_lower_receive_time_improves_the_offset() {
        let mut clocks = Clocks::default();
        clocks.wall(powerpc(10), at(10, 0, 30));
        assert_eq!(clocks.wall(powerpc(20), at(10, 0, 30)), at(10, 0, 30));
        assert_eq!(clocks.wall(powerpc(30), at(10, 0, 40)), at(10, 0, 40));
    }

    #[test]
    fn the_two_processors_have_their_own_offsets() {
        let mut clocks = Clocks::default();
        clocks.wall(powerpc(1000), at(10, 0, 0));
        assert_eq!(clocks.wall(iosu(5), at(10, 0, 3)), at(10, 0, 3));
        assert_eq!(clocks.wall(powerpc(1010), at(10, 0, 10)), at(10, 0, 10));
    }

    #[test]
    fn an_uptime_going_back_is_a_restart() {
        let mut clocks = Clocks::default();
        clocks.wall(powerpc(3000), at(10, 0, 0));
        assert_eq!(clocks.wall(powerpc(10), at(11, 0, 0)), at(11, 0, 0));
        assert_eq!(clocks.wall(powerpc(20), at(11, 0, 10)), at(11, 0, 10));
    }

    #[test]
    fn lines_a_little_out_of_order_are_not_a_restart() {
        let mut clocks = Clocks::default();
        clocks.wall(powerpc(100), at(10, 0, 0));
        assert_eq!(clocks.wall(powerpc(98), at(10, 0, 0)), at(9, 59, 58));
    }

    #[test]
    fn midnight_does_not_break_the_offset() {
        let mut clocks = Clocks::default();
        clocks.wall(powerpc(1000), at(23, 59, 0));
        assert_eq!(clocks.wall(powerpc(1100), at(0, 0, 40)), at(0, 0, 40));
        assert_eq!(clocks.wall(powerpc(1110), at(0, 0, 50)), at(0, 0, 50));
    }
}
