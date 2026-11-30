//! Optional Wii U interface sounds with a clearly labeled generated fallback.

use rodio::{Decoder, DeviceSinkBuilder, Player, Source};
use std::fs::{self, File};
use std::io::{self, BufReader};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Navigate,
    Confirm,
    Back,
    Startup,
    Connected,
    Dialog,
}

impl Cue {
    const ALL: [Self; 6] = [
        Self::Navigate,
        Self::Confirm,
        Self::Back,
        Self::Startup,
        Self::Connected,
        Self::Dialog,
    ];

    const fn filename(self) -> &'static str {
        match self {
            Self::Navigate => "navigate.wav",
            Self::Confirm => "confirm.wav",
            Self::Back => "back.wav",
            Self::Startup => "startup.wav",
            Self::Connected => "connected.wav",
            Self::Dialog => "dialog.wav",
        }
    }

    const fn fallback_filename(self) -> &'static str {
        match self {
            Self::Navigate => "generated-navigate.wav",
            Self::Confirm => "generated-confirm.wav",
            Self::Back => "generated-back.wav",
            Self::Startup => "generated-startup.wav",
            Self::Connected => "generated-connected.wav",
            Self::Dialog => "generated-dialog.wav",
        }
    }

    const fn tones(self) -> &'static [(u16, u16)] {
        match self {
            Self::Navigate => &[(660, 70)],
            Self::Confirm => &[(784, 65), (988, 110)],
            Self::Back => &[(587, 70), (440, 90)],
            Self::Startup => &[(523, 100), (659, 100), (784, 150)],
            Self::Connected => &[(784, 65), (988, 110)],
            Self::Dialog => &[(659, 55), (784, 90)],
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(true);
static WAITING: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_REQUESTED: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_COMPLETE: AtomicBool = AtomicBool::new(false);
static PLAYBACK_AVAILABLE: AtomicBool = AtomicBool::new(false);
static CUE_EPOCH: AtomicU64 = AtomicU64::new(0);
static WAITING_EPOCH: AtomicU64 = AtomicU64::new(0);
static SENDER: OnceLock<SyncSender<AudioMessage>> = OnceLock::new();

enum AudioMessage {
    Play { cue: Cue, epoch: u64 },
    Wake,
    Shutdown,
}

/// Start the persistent output stream. The stream stays open, including while muted or idle.
pub fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }

    let (sender, receiver) = sync_channel::<AudioMessage>(16);
    let thread_sender = sender.clone();
    match thread::Builder::new()
        .name("wiiu-ui-audio".into())
        .spawn(move || audio_worker(receiver))
    {
        Ok(_) => {
            let _ = SENDER.set(thread_sender);
        }
        Err(error) => {
            eprintln!("Could not start interface sounds: {error}");
            STARTED.store(false, Ordering::Release);
        }
    }
}

/// Queue a short sound without blocking the interface. A full queue drops the cue.
pub fn play(cue: Cue) {
    if !enabled() {
        return;
    }

    if let Some(sender) = SENDER.get() {
        match sender.try_send(AudioMessage::Play {
            cue,
            epoch: CUE_EPOCH.load(Ordering::Acquire),
        }) {
            Ok(()) | Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Disconnected(_)) => {}
        }
    }
}

pub fn set_enabled(enabled: bool) {
    if ENABLED.swap(enabled, Ordering::AcqRel) != enabled {
        CUE_EPOCH.fetch_add(1, Ordering::AcqRel);
        wake_worker();
    }
}

/// Play the Wii U menu waiting sound on its own lane while disconnected.
pub fn set_waiting(waiting: bool) {
    if WAITING.swap(waiting, Ordering::AcqRel) != waiting {
        WAITING_EPOCH.fetch_add(1, Ordering::AcqRel);
        wake_worker();
    }
}

/// Stop both playback lanes and close the persistent output stream.
pub fn shutdown() {
    SHUTDOWN_REQUESTED.store(true, Ordering::Release);
    ENABLED.store(false, Ordering::Release);
    WAITING.store(false, Ordering::Release);
    CUE_EPOCH.fetch_add(1, Ordering::AcqRel);
    WAITING_EPOCH.fetch_add(1, Ordering::AcqRel);
    PLAYBACK_AVAILABLE.store(false, Ordering::Release);

    let Some(sender) = SENDER.get() else {
        return;
    };

    let deadline = std::time::Instant::now() + Duration::from_millis(300);
    let mut message = AudioMessage::Shutdown;

    loop {
        match sender.try_send(message) {
            Ok(()) => break,
            Err(TrySendError::Disconnected(_)) => break,
            Err(TrySendError::Full(returned)) => message = returned,
        }

        if std::time::Instant::now() >= deadline {
            break;
        }

        thread::sleep(Duration::from_millis(2));
    }

    let deadline = std::time::Instant::now() + Duration::from_secs(1);
    while !SHUTDOWN_COMPLETE.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

/// Describes whether supplied original sounds cover all cues or use fallback tones.
pub fn source_status() -> String {
    let original = Cue::ALL
        .into_iter()
        .filter(|cue| cue_path(*cue).is_file())
        .count();
    if original == Cue::ALL.len() {
        format!("Wii U system sounds: {original} of {} cues", Cue::ALL.len())
    } else if original == 0 {
        "Wii U system sounds unavailable; using generated tones".into()
    } else {
        format!(
            "Wii U system sounds: {original} of {} cues; others use generated tones",
            Cue::ALL.len()
        )
    }
}

pub fn playback_available() -> bool {
    PLAYBACK_AVAILABLE.load(Ordering::Acquire)
}

fn wake_worker() {
    if let Some(sender) = SENDER.get() {
        let _ = sender.try_send(AudioMessage::Wake);
    }
}

fn audio_worker(receiver: std::sync::mpsc::Receiver<AudioMessage>) {
    let mut stream = match DeviceSinkBuilder::open_default_sink() {
        Ok(mut stream) => {
            stream.log_on_drop(false);
            PLAYBACK_AVAILABLE.store(true, Ordering::Release);
            Some(stream)
        }
        Err(error) => {
            eprintln!("No audio output for interface sounds: {error}");
            None
        }
    };

    let Some(output) = stream.as_ref() else {
        while !SHUTDOWN_REQUESTED.load(Ordering::Acquire) {
            match receiver.recv_timeout(Duration::from_millis(50)) {
                Ok(AudioMessage::Shutdown) => break,
                Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        PLAYBACK_AVAILABLE.store(false, Ordering::Release);
        SHUTDOWN_COMPLETE.store(true, Ordering::Release);
        return;
    };

    let mixer = output.mixer().clone();
    let mut cues = Vec::new();
    let mut waiting = Player::connect_new(&mixer);
    let mut observed_cue_epoch = CUE_EPOCH.load(Ordering::Acquire);
    let mut observed_waiting_epoch = WAITING_EPOCH.load(Ordering::Acquire);
    let mut observed_enabled = enabled();
    let mut waiting_playing = false;
    let mut waiting_attempted = false;
    let mut last_navigate = None;

    loop {
        if SHUTDOWN_REQUESTED.load(Ordering::Acquire) {
            PLAYBACK_AVAILABLE.store(false, Ordering::Release);
            drop(cues);
            drop(waiting);
            drop(stream.take());
            SHUTDOWN_COMPLETE.store(true, Ordering::Release);
            return;
        }

        let cue_epoch = CUE_EPOCH.load(Ordering::Acquire);
        if cue_epoch != observed_cue_epoch {
            cues.clear();
            observed_cue_epoch = cue_epoch;
        }

        let waiting_epoch = WAITING_EPOCH.load(Ordering::Acquire);
        if waiting_epoch != observed_waiting_epoch {
            drop(waiting);
            waiting = Player::connect_new(&mixer);
            waiting_playing = false;
            waiting_attempted = false;
            observed_waiting_epoch = waiting_epoch;
        }

        let is_enabled = enabled();
        if !is_enabled && observed_enabled {
            cues.clear();
            drop(waiting);
            waiting = Player::connect_new(&mixer);
            waiting_playing = false;
            waiting_attempted = false;
        }

        observed_enabled = is_enabled;

        if is_enabled && WAITING.load(Ordering::Acquire) && !waiting_playing && !waiting_attempted {
            waiting_attempted = true;
            match wav_for_path(named_path("SE_CMN_WAITING.wav")) {
                Ok(path) => match decode(path) {
                    Ok(source) => {
                        waiting.append(source.repeat_infinite());
                        waiting.play();
                        waiting_playing = true;
                    }
                    Err(error) => eprintln!("Could not prepare Wii U waiting sound: {error}"),
                },
                Err(error) => eprintln!("Could not find Wii U waiting sound: {error}"),
            }
        }

        let message = match receiver.recv_timeout(Duration::from_millis(20)) {
            Ok(message) => message,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };

        match message {
            AudioMessage::Play { cue, epoch } => {
                if !enabled() || epoch != CUE_EPOCH.load(Ordering::Acquire) {
                    continue;
                }

                if cue == Cue::Navigate
                    && last_navigate.is_some_and(|at: std::time::Instant| {
                        at.elapsed() < Duration::from_millis(80)
                    })
                {
                    continue;
                }

                match wav_for(cue) {
                    Ok(path) => match decode(path) {
                        Ok(source) => {
                            append_cue(&mixer, &mut cues, source);
                        }
                        Err(error) => eprintln!("Could not decode Wii U UI sound: {error}"),
                    },
                    Err(error) => eprintln!("Could not prepare Wii U UI sound: {error}"),
                }

                if cue == Cue::Navigate {
                    last_navigate = Some(std::time::Instant::now());
                }
            }
            AudioMessage::Wake => {}
            AudioMessage::Shutdown => {
                drop(cues);
                drop(waiting);
                PLAYBACK_AVAILABLE.store(false, Ordering::Release);
                drop(stream.take());
                SHUTDOWN_COMPLETE.store(true, Ordering::Release);
                return;
            }
        }
    }
}

fn append_cue(
    mixer: &rodio::mixer::Mixer,
    cues: &mut Vec<Player>,
    source: impl Source + Send + 'static,
) {
    cues.retain(|player| !player.empty());
    if cues.len() >= 16 {
        return;
    }

    let player = Player::connect_new(mixer);
    player.append(source);
    cues.push(player);
}

fn decode(path: PathBuf) -> io::Result<Decoder<BufReader<File>>> {
    let file = File::open(path)?;
    Decoder::try_from(BufReader::new(file))
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn cue_path(cue: Cue) -> PathBuf {
    let named = match cue {
        Cue::Navigate => "SE_CMN_SELECT_DPD.wav",
        Cue::Confirm => "SE_CMN_DECIDE_2.wav",
        Cue::Back => "SE_CMN_CANCEL_2.wav",
        Cue::Startup => "SE_MEN_CUBE_APPEAR.wav",
        Cue::Connected => "SE_CMN_FINISH_2.wav",
        Cue::Dialog => "SE_MEN_DIALOG_PRESENT.wav",
    };

    for root in asset_roots() {
        for filename in [named, cue.filename()] {
            let path = root.join(filename);
            if path.is_file() {
                return path;
            }
        }
    }

    named_path(named)
}

fn asset_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(path) = std::env::var_os("WIIU_UI_ASSETS").filter(|p| !p.is_empty()) {
        roots.push(PathBuf::from(path));
    }

    roots.push(crate::settings::data_directory().join("system-ui"));
    roots.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/system-sounds/wiiu-menu/named"),
    );
    roots
}

fn named_path(name: &str) -> PathBuf {
    asset_roots()
        .into_iter()
        .map(|root| root.join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../build/system-sounds/wiiu-menu/named")
                .join(name)
        })
}

fn fallback_path(cue: Cue) -> PathBuf {
    crate::settings::data_directory()
        .join("ui-audio-cache")
        .join(cue.fallback_filename())
}

fn wav_for(cue: Cue) -> io::Result<PathBuf> {
    let supplied = cue_path(cue);
    if supplied.is_file() {
        return Ok(supplied);
    }
    wav_for_path(fallback_path(cue))
}

fn wav_for_path(path: PathBuf) -> io::Result<PathBuf> {
    if path.is_file() {
        return Ok(path);
    }
    // Only cue fallback files are synthesized. Waiting audio must come from the supplied assets.
    let cue = Cue::ALL
        .into_iter()
        .find(|cue| fallback_path(*cue) == path)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("sound file not found: {}", path.display()),
            )
        })?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    fs::write(&path, synthesize(cue))?;
    Ok(path)
}

fn synthesize(cue: Cue) -> Vec<u8> {
    const RATE: u32 = 22_050;
    let notes = cue.tones();
    let total_frames = notes
        .iter()
        .map(|(_, ms)| *ms as u32 * RATE / 1000)
        .sum::<u32>();
    let data_len = total_frames * 2;
    let mut wav = Vec::with_capacity((44 + data_len) as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    let mut phase = 0.0_f64;

    for &(frequency, duration_ms) in notes {
        let frames = duration_ms as u32 * RATE / 1000;
        let fade_frames = (RATE / 100).min(frames / 3);

        for frame in 0..frames {
            phase += std::f64::consts::TAU * frequency as f64 / RATE as f64;
            let fade = (frame.min(frames - frame - 1).min(fade_frames) as f64
                / fade_frames.max(1) as f64)
                .min(1.0);
            let sample = (phase.sin() * 2_000.0 * fade) as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
        }
    }

    wav
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::mixer::mixer as create_mixer;
    use std::num::NonZero;

    #[test]
    fn generated_fallbacks_are_small_pcm_wavs() {
        for cue in Cue::ALL {
            let wav = synthesize(cue);
            assert_eq!(&wav[..4], b"RIFF");
            assert_eq!(&wav[8..16], b"WAVEfmt ");
            assert_eq!(&wav[20..22], &1_u16.to_le_bytes());
            assert_eq!(&wav[24..28], &22_050_u32.to_le_bytes());
            assert_eq!(&wav[36..40], b"data");
            assert_eq!(
                wav.len(),
                u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize + 44
            );
            assert!(wav.len() < 30_000);
        }
    }

    #[test]
    fn a_new_effect_overlaps_without_cutting_off_the_previous_effect() {
        let (mixer, mut output) =
            create_mixer(NonZero::new(1).unwrap(), NonZero::new(44_100).unwrap());
        let mut cues = Vec::new();
        let samples = |value, count| {
            rodio::buffer::SamplesBuffer::new(
                NonZero::new(1).unwrap(),
                NonZero::new(44_100).unwrap(),
                vec![value; count],
            )
        };

        append_cue(&mixer, &mut cues, samples(0.2, 8_820));

        for _ in 0..1_000 {
            let _ = output.next().unwrap();
        }

        append_cue(&mixer, &mut cues, samples(0.3, 2_205));
        let mixed: Vec<_> = (0..10_000).filter_map(|_| output.next()).collect();
        assert!(mixed.iter().any(|sample| (*sample - 0.5).abs() < 0.001));
        let first_effect_samples = mixed
            .iter()
            .filter(|sample| (**sample - 0.2).abs() < 0.001)
            .count();
        assert!(
            first_effect_samples > 4_000,
            "the first effect lost its tail"
        );
        cues.clear();

        for _ in 0..2_000 {
            let _ = output.next();
        }

        assert!(output.next().is_none());
    }

    #[test]
    fn cue_and_waiting_players_mix_and_can_be_cleared_without_hardware() {
        let (mixer, mut source) =
            create_mixer(NonZero::new(2).unwrap(), NonZero::new(44_100).unwrap());
        let cue = Player::connect_new(&mixer);
        let waiting = Player::connect_new(&mixer);

        let cue_buf = rodio::buffer::SamplesBuffer::new(
            NonZero::new(1).unwrap(),
            NonZero::new(44_100).unwrap(),
            vec![0.2_f32; 32],
        );
        let waiting_buf = rodio::buffer::SamplesBuffer::new(
            NonZero::new(1).unwrap(),
            NonZero::new(44_100).unwrap(),
            vec![0.3_f32; 32],
        );

        cue.append(cue_buf);
        waiting.append(waiting_buf.repeat_infinite());

        let mixed: Vec<_> = (0..2_048).filter_map(|_| source.next()).collect();
        assert!(mixed.iter().any(|sample| *sample > 0.3), "{mixed:?}");
        drop(waiting);
        drop(cue);

        for _ in 0..2_000 {
            if source.next().is_none() {
                return;
            }
        }

        panic!("stopped player sources remained in the mixer");
    }
}
