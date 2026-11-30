use std::{
    collections::{HashSet, VecDeque},
    net::{IpAddr, SocketAddr, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};

use crate::performance::{Capture, Frame, ResourceSample, Thread, Zone};

const PORT: u16 = 7971;
const HEADER_LEN: usize = 48;
const ZONE_LEN: usize = 20;
const RESOURCE_LEN: usize = 40;
const MAX_PACKET: usize = 172;
const MAX_FRAMES: usize = 600;
const MAX_ZONES: usize = 2_400;
const MAX_RESOURCES: usize = 300;
const RESOURCE_HISTORY_SECONDS: u64 = 60;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const READ_TIMEOUT: Duration = Duration::from_millis(100);
const MIN_CAPTURE_INTERVAL: Duration = Duration::from_millis(100);
const SUBSCRIBE_INTERVAL: Duration = Duration::from_secs(1);
const MAX_PACKETS_PER_POLL: usize = 128;
const RETIRED_SESSION_LIMIT: usize = 32;
const SUBSCRIBE: &[u8; 5] = b"WUPF1";

/// Receives bounded, rolling snapshots from an instrumented application.
/// Call `poll` from a background thread because it may wait for one UDP timeout.
pub struct LiveReceiver {
    socket: UdpSocket,
    session: Option<u64>,
    retired_sessions: VecDeque<u64>,
    tick_hz: Option<u64>,
    program: Option<&'static str>,
    last_sequence: Option<u32>,
    last_frame_at: Instant,
    last_capture_at: Option<Instant>,
    frames: Vec<Frame>,
    zones: Vec<Zone>,
    resources: Vec<ResourceSample>,
    dropped_events: u64,
    last_frame_end: Option<u64>,
    last_subscribe_at: Option<Instant>,
}

impl LiveReceiver {
    pub fn connect(console: &str) -> Result<Self, String> {
        let peer = resolve_peer(console)?;
        let bind_addr = if peer.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        };

        let socket = UdpSocket::bind(bind_addr)
            .map_err(|error| format!("Could not open the live performance socket: {error}"))?;
        socket.connect(peer).map_err(|error| {
            format!("Could not connect to performance endpoint {peer}: {error}")
        })?;
        socket
            .set_read_timeout(Some(READ_TIMEOUT))
            .map_err(|error| format!("Could not configure the live performance socket: {error}"))?;

        Ok(Self {
            socket,
            session: None,
            retired_sessions: VecDeque::new(),
            tick_hz: None,
            program: None,
            last_sequence: None,
            last_frame_at: Instant::now(),
            last_capture_at: None,
            frames: Vec::new(),
            zones: Vec::new(),
            resources: Vec::new(),
            dropped_events: 0,
            last_frame_end: None,
            last_subscribe_at: None,
        })
    }

    /// Refreshes the subscription, receives available datagrams, and returns a
    /// snapshot at most ten times per second. A quiet agent is diagnosed after
    /// five seconds so the UI can explain how to enable instrumentation.
    pub fn poll(&mut self) -> Result<Option<Capture>, String> {
        let now = Instant::now();

        if self
            .last_subscribe_at
            .is_none_or(|at| now.duration_since(at) >= SUBSCRIBE_INTERVAL)
        {
            self.socket.send(SUBSCRIBE).map_err(|error| {
                format!("Could not subscribe to live performance data: {error}")
            })?;
            self.last_subscribe_at = Some(now);
        }

        let mut packet = [0u8; MAX_PACKET + 1];
        let mut packet_count = 0;

        match self.socket.recv(&mut packet) {
            Ok(length) => {
                self.accept_packet(&packet[..length])?;
                packet_count += 1;

                while packet_count < MAX_PACKETS_PER_POLL {
                    match self.socket.set_nonblocking(true) {
                        Ok(()) => {}
                        Err(error) => {
                            return Err(format!("Could not read performance packets: {error}"));
                        }
                    }

                    let received = self.socket.recv(&mut packet);
                    let blocking = self.socket.set_nonblocking(false);
                    if let Err(error) = blocking {
                        return Err(format!(
                            "Could not restore performance socket timeout: {error}"
                        ));
                    }

                    match received {
                        Ok(length) => {
                            self.accept_packet(&packet[..length])?;
                            packet_count += 1;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(error) => {
                            return Err(format!("Could not read performance packets: {error}"));
                        }
                    }
                }
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
                let message = "Nothing on the console is listening on UDP 7971. Check that the instrumented application is running and that performance capture is enabled.";
                return Err(message.into());
            }
            Err(error) => return Err(format!("Could not read performance packets: {error}")),
        }

        if self.last_frame_at.elapsed() >= FRAME_TIMEOUT {
            let message = "Live performance frames stopped arriving. Check that the instrumented application is running and that performance capture is enabled.";
            return Err(message.into());
        }

        if self.frames.is_empty() {
            return Ok(None);
        }

        let now = Instant::now();

        if self
            .last_capture_at
            .is_some_and(|at| now.duration_since(at) < MIN_CAPTURE_INTERVAL)
        {
            return Ok(None);
        }

        self.last_capture_at = Some(now);
        Ok(Some(self.capture()))
    }

    fn accept_packet(&mut self, packet: &[u8]) -> Result<(), String> {
        let sample = parse_packet(packet)?;
        if self.retired_sessions.contains(&sample.session) {
            return Ok(());
        }

        if self.session != Some(sample.session) {
            if let Some(previous_session) = self.session.replace(sample.session) {
                self.retired_sessions.push_back(previous_session);
                while self.retired_sessions.len() > RETIRED_SESSION_LIMIT {
                    self.retired_sessions.pop_front();
                }
            }

            self.tick_hz = Some(sample.tick_hz);
            self.program = Some(sample.program);
            self.last_sequence = None;
            self.frames.clear();
            self.zones.clear();
            self.resources.clear();
            self.dropped_events = 0;
            self.last_frame_end = None;
        } else if self.program != Some(sample.program) {
            return Err("The program changed during a live capture session".into());
        } else if self.tick_hz != Some(sample.tick_hz) {
            return Err("The tick frequency changed during a live capture session".into());
        }

        if let Some(previous) = self.last_sequence {
            let delta = sample.sequence.wrapping_sub(previous);
            if delta == 0 || delta >= (1 << 31) {
                return Ok(());
            }
            self.dropped_events = self.dropped_events.saturating_add(u64::from(delta - 1));
        }

        if self.last_frame_end.is_some_and(|end| sample.start < end) {
            let message = "Live performance frame timestamps moved backwards. The instrumented application should start a new capture session after its clock resets.";
            return Err(message.into());
        }

        self.last_sequence = Some(sample.sequence);
        self.last_frame_end = Some(sample.end);
        self.last_frame_at = Instant::now();
        self.frames.push(Frame {
            id: sample.sequence,
            start: sample.start,
            end: sample.end,
        });

        self.zones
            .extend(sample.zones.into_iter().map(|(name, start, end)| Zone {
                thread_id: 1,
                name: name.to_string(),
                start,
                end,
            }));
        if let Some(resource) = sample.resource {
            match self.resources.last_mut() {
                Some(previous) if resource.at < previous.at => {}
                Some(previous) if resource.at == previous.at => *previous = resource,
                _ => self.resources.push(resource),
            }
        }

        while self.frames.len() > MAX_FRAMES {
            self.frames.remove(0);
        }

        if let Some(first_frame) = self.frames.first() {
            self.zones.retain(|zone| zone.start >= first_frame.start);
        }

        if let Some(last_frame) = self.frames.last() {
            let history = self
                .tick_hz
                .unwrap_or(1)
                .saturating_mul(RESOURCE_HISTORY_SECONDS);
            let cutoff = last_frame.end.saturating_sub(history);
            while self.resources.len() > 1 && self.resources[1].at < cutoff {
                self.resources.remove(0);
            }
        }

        while self.zones.len() > MAX_ZONES {
            self.zones.remove(0);
        }

        while self.resources.len() > MAX_RESOURCES {
            self.resources.remove(0);
        }

        Ok(())
    }

    fn capture(&self) -> Capture {
        Capture {
            schema: 1,
            program: self.program.unwrap_or("Live capture").into(),
            tick_hz: self.tick_hz.unwrap_or(1),
            dropped_events: self.dropped_events,
            threads: vec![Thread {
                id: 1,
                name: "Main thread".into(),
            }],
            frames: self.frames.clone(),
            zones: self.zones.clone(),
            resources: self.resources.clone(),
        }
    }
}

struct Sample<'a> {
    session: u64,
    program: &'static str,
    tick_hz: u64,
    sequence: u32,
    start: u64,
    end: u64,
    zones: Vec<(&'static str, u64, u64)>,
    resource: Option<ResourceSample>,
    _packet: &'a [u8],
}

fn parse_packet(packet: &[u8]) -> Result<Sample<'_>, String> {
    if packet.len() < HEADER_LEN || packet.len() > MAX_PACKET {
        return Err(format!(
            "Invalid live performance packet size: {} bytes",
            packet.len()
        ));
    }

    if &packet[..4] != b"WUPF" {
        return Err("Unrecognized live performance packet header".into());
    }

    let (header_len, version, program) = match read_u32(packet, 4) {
        1 => (HEADER_LEN, 1, "GX2 quad (live)"),
        2 if packet.len() >= HEADER_LEN + 4 => match read_u32(packet, HEADER_LEN) {
            1 => (HEADER_LEN + 4, 2, "GX2 quad (live)"),
            2 => (HEADER_LEN + 4, 2, "Celeste (live)"),
            _ => return Err("Unknown live performance program".into()),
        },
        3 if packet.len() >= HEADER_LEN + 4 => match read_u32(packet, HEADER_LEN) {
            2 => (HEADER_LEN + 4, 3, "Celeste (live)"),
            _ => return Err("Unknown live performance program".into()),
        },
        _ => return Err("Unsupported live performance version".into()),
    };

    let session = read_u64(packet, 8);
    let tick_hz = read_u64(packet, 16);
    let sequence = read_u32(packet, 24);
    let start = read_u64(packet, 28);
    let end = read_u64(packet, 36);
    let zone_count = read_u32(packet, 44) as usize;
    let zones_end = header_len + zone_count * ZONE_LEN;
    let expected_len = zones_end + if version == 3 { RESOURCE_LEN } else { 0 };
    if zone_count > 4 || packet.len() != expected_len {
        return Err("Live performance packet length does not match its zone count".into());
    }

    if !(1..=1_000_000_000_000).contains(&tick_hz) {
        return Err("Live performance packet has an invalid tick frequency".into());
    }

    if end <= start {
        return Err("Live performance packet has an invalid frame range".into());
    }

    let mut seen = HashSet::with_capacity(zone_count);
    let mut zones = Vec::with_capacity(zone_count);

    for index in 0..zone_count {
        let offset = header_len + index * ZONE_LEN;
        let kind = read_u32(packet, offset);
        let name = match (program, kind) {
            ("GX2 quad (live)", 1) => "Begin render",
            ("GX2 quad (live)", 2) => "TV commands",
            ("GX2 quad (live)", 3) => "GamePad commands",
            ("GX2 quad (live)", 4) => "Finish render",
            ("Celeste (live)", 5) => "Between presents",
            ("Celeste (live)", 6) => "Presentation commands",
            ("Celeste (live)", 7) => "Vsync wait",
            ("Celeste (live)", 8) => "Previous frame wait",
            _ => return Err(format!("Unknown live performance zone kind {kind}")),
        };

        let zone_start = read_u64(packet, offset + 4);
        let zone_end = read_u64(packet, offset + 12);

        if !seen.insert(kind) {
            return Err(format!("Duplicate live performance zone kind {kind}"));
        }

        if zone_end <= zone_start || zone_start < start || zone_end > end {
            return Err(format!(
                "Live performance zone '{name}' has an invalid range"
            ));
        }

        zones.push((name, zone_start, zone_end));
    }

    let resource = if version == 3 {
        let at = read_u64(packet, zones_end);
        let flags = read_u32(packet, zones_end + 8);
        if flags & !1 != 0 {
            return Err("Live resource sample has unknown flags".into());
        }

        if at > end {
            return Err("A live resource sample comes after its frame".into());
        }

        let cpu_values = [
            read_u32(packet, zones_end + 12),
            read_u32(packet, zones_end + 16),
            read_u32(packet, zones_end + 20),
        ];
        if flags & 1 != 0 && cpu_values.iter().any(|value| *value > 10_000) {
            return Err("Live resource sample has invalid CPU utilization".into());
        }

        let mem1_used = u64::from(read_u32(packet, zones_end + 24));
        let mem1_total = u64::from(read_u32(packet, zones_end + 28));
        let mem2_used = u64::from(read_u32(packet, zones_end + 32));
        let mem2_total = u64::from(read_u32(packet, zones_end + 36));
        if mem1_total == 0 || mem1_used > mem1_total || mem2_total == 0 || mem2_used > mem2_total {
            return Err("Live resource sample has invalid memory usage".into());
        }

        Some(ResourceSample {
            at,
            cpu_percent: (flags & 1 != 0).then(|| cpu_values.map(|value| value as f32 / 100.)),
            mem1_used,
            mem1_total,
            mem2_used,
            mem2_total,
        })
    } else {
        None
    };

    Ok(Sample {
        session,
        program,
        tick_hz,
        sequence,
        start,
        end,
        zones,
        resource,
        _packet: packet,
    })
}

fn resolve_peer(console: &str) -> Result<SocketAddr, String> {
    let text = console.trim();
    if let Ok(address) = text.parse::<SocketAddr>() {
        return Ok(SocketAddr::new(address.ip(), PORT));
    }

    let host = text
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(text);
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(SocketAddr::new(address, PORT));
    }

    let host = text
        .rsplit_once(':')
        .filter(|(_, port)| port.parse::<u16>().is_ok())
        .map(|(host, _)| host)
        .unwrap_or(host);
    let host = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(host);
    (host, PORT)
        .to_socket_addrs()
        .map_err(|error| format!("Could not resolve console '{console}': {error}"))?
        .next()
        .ok_or_else(|| format!("Console address '{console}' resolved to no IP addresses"))
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(data[offset..offset + 4].try_into().expect("bounded field"))
}

fn read_u64(data: &[u8], offset: usize) -> u64 {
    u64::from_be_bytes(data[offset..offset + 8].try_into().expect("bounded field"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an authorized console and WIIU_PERFORMANCE_TEST_CONSOLE"]
    fn receive_instrumented_console_capture() {
        let target = std::env::var("WIIU_PERFORMANCE_TEST_CONSOLE")
            .expect("set WIIU_PERFORMANCE_TEST_CONSOLE explicitly");
        let mut receiver = LiveReceiver::connect(&target).unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut latest = None;

        while Instant::now() < deadline {
            if let Some(capture) = receiver.poll().unwrap() {
                latest = Some(capture);
            }
        }

        let capture = latest.expect("the instrumented application must be running");
        assert!(capture.frames.len() >= 10);
        assert!(!capture.zones.is_empty());
        let json = serde_json::to_string_pretty(&capture).unwrap();
        Capture::parse(&json).unwrap();

        if let Ok(path) = std::env::var("WIIU_PERFORMANCE_TEST_OUTPUT") {
            std::fs::write(path, json).unwrap();
        }

        println!(
            "{}: {} frames, {} zones, {} missing frames, {:.3} ms average",
            capture.program,
            capture.frames.len(),
            capture.zones.len(),
            capture.dropped_events,
            capture.average_frame_ms()
        );
    }

    fn packet(session: u64, sequence: u32, zones: &[(u32, u64, u64)]) -> Vec<u8> {
        packet_at(session, sequence, 100, zones)
    }

    fn packet_at(session: u64, sequence: u32, start: u64, zones: &[(u32, u64, u64)]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(b"WUPF");
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(&session.to_be_bytes());
        data.extend_from_slice(&1_000_000u64.to_be_bytes());
        data.extend_from_slice(&sequence.to_be_bytes());
        data.extend_from_slice(&start.to_be_bytes());
        data.extend_from_slice(&(start + 100).to_be_bytes());
        data.extend_from_slice(&(zones.len() as u32).to_be_bytes());

        for (kind, start, end) in zones {
            data.extend_from_slice(&kind.to_be_bytes());
            data.extend_from_slice(&start.to_be_bytes());
            data.extend_from_slice(&end.to_be_bytes());
        }

        data
    }

    fn celeste_v3_packet(sequence: u32, at: u64, flags: u32) -> Vec<u8> {
        let mut data = packet_at(9, sequence, 100, &[(5, 110, 120)]);
        data[4..8].copy_from_slice(&3u32.to_be_bytes());
        data.splice(48..48, 2u32.to_be_bytes());
        data.extend_from_slice(&at.to_be_bytes());
        data.extend_from_slice(&flags.to_be_bytes());

        for value in [
            4_500u32,
            2_500,
            1_000,
            25_000_000,
            32_000_000,
            64_000_000,
            128_000_000,
        ] {
            data.extend_from_slice(&value.to_be_bytes());
        }

        data
    }

    fn celeste_v2_packet(session: u64, sequence: u32, start: u64) -> Vec<u8> {
        let mut data = packet_at(session, sequence, start, &[]);
        data[4..8].copy_from_slice(&2u32.to_be_bytes());
        data.splice(48..48, 2u32.to_be_bytes());
        data
    }

    #[test]
    fn parses_v3_celeste_resource_telemetry() {
        let packet = celeste_v3_packet(1, 90, 1);
        let sample = parse_packet(&packet).unwrap();
        assert_eq!(sample.program, "Celeste (live)");

        let resource = sample.resource.unwrap();
        assert_eq!(resource.at, 90);
        assert_eq!(resource.cpu_percent, Some([45., 25., 10.]));
        assert_eq!(
            (resource.mem1_used, resource.mem1_total),
            (25_000_000, 32_000_000)
        );
        assert_eq!(
            (resource.mem2_used, resource.mem2_total),
            (64_000_000, 128_000_000)
        );

        let packet_without_cpu = celeste_v3_packet(1, 90, 0);
        let unknown_cpu = parse_packet(&packet_without_cpu).unwrap();
        assert_eq!(unknown_cpu.resource.unwrap().cpu_percent, None);

        assert!(parse_packet(&celeste_v3_packet(1, 90, 2)).is_err());
        assert!(parse_packet(&celeste_v3_packet(1, 90, 3)).is_err());

        let mut invalid = celeste_v3_packet(1, 90, 1);
        invalid[84..88].copy_from_slice(&10_001u32.to_be_bytes());
        assert!(parse_packet(&invalid).is_err());

        let mut invalid = celeste_v3_packet(1, 90, 1);
        invalid[72..80].copy_from_slice(&201u64.to_be_bytes());
        assert!(parse_packet(&invalid).is_err());

        let mut invalid = celeste_v3_packet(1, 90, 1);
        invalid[96..100].copy_from_slice(&32_000_001u32.to_be_bytes());
        assert!(parse_packet(&invalid).is_err());

        let mut invalid = celeste_v3_packet(1, 90, 1);
        invalid.pop();
        assert!(parse_packet(&invalid).is_err());
    }

    #[test]
    fn v2_and_v3_frames_can_share_a_session_and_keep_optional_cpu() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut receiver = LiveReceiver {
            socket,
            session: None,
            retired_sessions: VecDeque::new(),
            tick_hz: None,
            program: None,
            last_sequence: None,
            last_frame_at: Instant::now(),
            last_capture_at: None,
            frames: Vec::new(),
            zones: Vec::new(),
            resources: Vec::new(),
            dropped_events: 0,
            last_frame_end: None,
            last_subscribe_at: None,
        };

        receiver
            .accept_packet(&celeste_v3_packet(1, 90, 0))
            .unwrap();
        receiver
            .accept_packet(&celeste_v2_packet(9, 2, 200))
            .unwrap();

        assert_eq!(receiver.resources.len(), 1);
        assert_eq!(receiver.resources[0].cpu_percent, None);
        assert_eq!(receiver.capture().resources.len(), 1);

        let mut next = celeste_v3_packet(3, 290, 1);
        next[8..16].copy_from_slice(&9u64.to_be_bytes());
        next[28..36].copy_from_slice(&300u64.to_be_bytes());
        next[36..44].copy_from_slice(&400u64.to_be_bytes());
        next[56..64].copy_from_slice(&310u64.to_be_bytes());
        next[64..72].copy_from_slice(&320u64.to_be_bytes());
        let sample_offset = next.len() - RESOURCE_LEN;
        next[sample_offset..sample_offset + 8].copy_from_slice(&390u64.to_be_bytes());

        receiver.accept_packet(&next).unwrap();
        assert_eq!(receiver.resources.len(), 2);
        assert_eq!(receiver.resources[1].cpu_percent, Some([45., 25., 10.]));
    }

    #[test]
    fn celeste_packets_identify_the_program_and_presentation_zones() {
        let mut data = packet(
            7,
            10,
            &[(5, 100, 110), (6, 110, 130), (7, 130, 180), (8, 180, 190)],
        );
        data[4..8].copy_from_slice(&2u32.to_be_bytes());
        data.splice(48..48, 2u32.to_be_bytes());

        let sample = parse_packet(&data).unwrap();
        assert_eq!(sample.program, "Celeste (live)");
        assert_eq!(sample.zones[0].0, "Between presents");
        assert_eq!(sample.zones[3].0, "Previous frame wait");

        data[48..52].copy_from_slice(&99u32.to_be_bytes());
        assert!(parse_packet(&data).is_err());

        data[48..52].copy_from_slice(&1u32.to_be_bytes());
        assert!(parse_packet(&data).is_err());
    }

    #[test]
    fn parses_valid_packet_and_rejects_bad_data() {
        let valid = packet(7, 10, &[(1, 110, 130), (4, 140, 190)]);
        let parsed = parse_packet(&valid).unwrap();
        assert_eq!(
            (parsed.session, parsed.sequence, parsed.zones.len()),
            (7, 10, 2)
        );

        assert!(parse_packet(&valid[..valid.len() - 1]).is_err());
        assert!(parse_packet(&packet(7, 10, &[(9, 110, 130)])).is_err());
        assert!(parse_packet(&packet(7, 10, &[(1, 110, 130), (1, 140, 150)])).is_err());
        assert!(parse_packet(&packet(7, 10, &[(1, 99, 130)])).is_err());
    }

    #[test]
    fn gaps_duplicates_sessions_and_rolling_bounds() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(READ_TIMEOUT)).unwrap();

        let mut receiver = LiveReceiver {
            socket,
            session: None,
            retired_sessions: VecDeque::new(),
            tick_hz: None,
            program: None,
            last_sequence: None,
            last_frame_at: Instant::now(),
            last_capture_at: None,
            frames: Vec::new(),
            zones: Vec::new(),
            resources: Vec::new(),
            dropped_events: 0,
            last_frame_end: None,
            last_subscribe_at: None,
        };

        receiver
            .accept_packet(&packet_at(1, 2, 100, &[(1, 110, 120)]))
            .unwrap();
        receiver
            .accept_packet(&packet_at(1, 5, 200, &[(2, 230, 240)]))
            .unwrap();
        receiver.accept_packet(&packet(1, 4, &[])).unwrap();
        assert_eq!(receiver.dropped_events, 2);
        assert_eq!(receiver.frames.len(), 2);

        receiver.accept_packet(&packet_at(2, 1, 100, &[])).unwrap();
        assert_eq!(receiver.dropped_events, 0);
        assert_eq!(receiver.frames.len(), 1);

        receiver.accept_packet(&packet_at(1, 6, 200, &[])).unwrap();
        assert_eq!(receiver.session, Some(2));
        assert_eq!(receiver.frames.len(), 1);

        for seq in 2..=(MAX_FRAMES as u32 + 2) {
            receiver
                .accept_packet(&packet_at(2, seq, 100 + u64::from(seq - 1) * 100, &[]))
                .unwrap();
        }

        assert_eq!(receiver.frames.len(), MAX_FRAMES);
        assert_eq!(receiver.zones.len(), 0);
        assert_eq!(receiver.frames.last().unwrap().id, MAX_FRAMES as u32 + 2);
    }

    #[test]
    fn accepts_sequence_wraparound() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut receiver = LiveReceiver {
            socket,
            session: None,
            retired_sessions: VecDeque::new(),
            tick_hz: None,
            program: None,
            last_sequence: None,
            last_frame_at: Instant::now(),
            last_capture_at: None,
            frames: Vec::new(),
            zones: Vec::new(),
            resources: Vec::new(),
            dropped_events: 0,
            last_frame_end: None,
            last_subscribe_at: None,
        };

        receiver
            .accept_packet(&packet_at(1, u32::MAX, 100, &[]))
            .unwrap();
        receiver.accept_packet(&packet_at(1, 0, 200, &[])).unwrap();
        assert_eq!(receiver.frames.len(), 2);
        assert_eq!(receiver.dropped_events, 0);
    }

    #[test]
    fn stream_timeout_is_reported_after_frames_have_arrived() {
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(peer.local_addr().unwrap()).unwrap();
        socket.set_read_timeout(Some(READ_TIMEOUT)).unwrap();

        let mut receiver = LiveReceiver {
            socket,
            session: Some(1),
            retired_sessions: VecDeque::new(),
            tick_hz: Some(1_000_000),
            program: Some("GX2 quad (live)"),
            last_sequence: Some(1),
            last_frame_at: Instant::now() - FRAME_TIMEOUT,
            last_capture_at: None,
            frames: vec![Frame {
                id: 1,
                start: 100,
                end: 200,
            }],
            zones: Vec::new(),
            resources: Vec::new(),
            dropped_events: 0,
            last_frame_end: Some(200),
            last_subscribe_at: Some(Instant::now()),
        };

        let error = receiver.poll().unwrap_err();
        assert!(error.contains("instrumented application"));
    }

    #[test]
    fn connected_receiver_subscribes_and_parses_loopback_datagram() {
        let peer = UdpSocket::bind("127.0.0.1:0").unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let peer_addr = peer.local_addr().unwrap();

        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(peer_addr).unwrap();
        socket.set_read_timeout(Some(READ_TIMEOUT)).unwrap();

        let mut receiver = LiveReceiver {
            socket,
            session: None,
            retired_sessions: VecDeque::new(),
            tick_hz: None,
            program: None,
            last_sequence: None,
            last_frame_at: Instant::now(),
            last_capture_at: None,
            frames: Vec::new(),
            zones: Vec::new(),
            resources: Vec::new(),
            dropped_events: 0,
            last_frame_end: None,
            last_subscribe_at: None,
        };

        let sender = std::thread::spawn(move || {
            let mut request = [0u8; 5];
            let (length, client) = peer.recv_from(&mut request).unwrap();
            assert_eq!(&request[..length], SUBSCRIBE);
            peer.send_to(&packet(5, 1, &[(1, 110, 130)]), client)
                .unwrap();
        });

        let capture = receiver.poll().unwrap().unwrap();
        sender.join().unwrap();
        assert_eq!(capture.program, "GX2 quad (live)");
        assert_eq!(capture.frames.len(), 1);
        assert_eq!(capture.zones[0].name, "Begin render");
    }

    #[test]
    fn resolves_host_ip_and_bracketed_ipv6_addresses() {
        assert_eq!(
            resolve_peer("127.0.0.1:1234").unwrap(),
            "127.0.0.1:7971".parse().unwrap()
        );
        assert_eq!(
            resolve_peer("[::1]").unwrap(),
            "[::1]:7971".parse().unwrap()
        );
        assert_eq!(
            resolve_peer("[::1]:1234").unwrap(),
            "[::1]:7971".parse().unwrap()
        );
    }
}
