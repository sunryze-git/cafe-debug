//! Optional Wii U interface sounds with a clearly labeled generated fallback.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Navigate,
    Confirm,
    Back,
    Startup,
}

impl Cue {
    const ALL: [Self; 4] = [Self::Navigate, Self::Confirm, Self::Back, Self::Startup];

    const fn filename(self) -> &'static str {
        match self {
            Self::Navigate => "navigate.wav",
            Self::Confirm => "confirm.wav",
            Self::Back => "back.wav",
            Self::Startup => "startup.wav",
        }
    }

    const fn fallback_filename(self) -> &'static str {
        match self {
            Self::Navigate => "generated-navigate.wav",
            Self::Confirm => "generated-confirm.wav",
            Self::Back => "generated-back.wav",
            Self::Startup => "generated-startup.wav",
        }
    }

    const fn tones(self) -> &'static [(u16, u16)] {
        match self {
            Self::Navigate => &[(660, 70)],
            Self::Confirm => &[(784, 65), (988, 110)],
            Self::Back => &[(587, 70), (440, 90)],
            Self::Startup => &[(523, 100), (659, 100), (784, 150)],
        }
    }
}

static ENABLED: AtomicBool = AtomicBool::new(true);
static SENDER: OnceLock<SyncSender<Cue>> = OnceLock::new();
static PLAYER: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Queue a short sound without blocking the interface. A full queue drops the cue.
pub fn play(cue: Cue) {
    if !ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let sender = SENDER.get_or_init(|| {
        let (sender, receiver) = sync_channel(3);
        if let Err(error) = thread::Builder::new()
            .name("wiiu-ui-audio".into())
            .spawn(move || {
                let mut last_played = None;
                for cue in receiver {
                    if !enabled()
                        || (cue == Cue::Navigate
                            && last_played.is_some_and(|at: Instant| {
                                at.elapsed() < Duration::from_millis(80)
                            }))
                    {
                        continue;
                    }
                    play_blocking(cue);
                    last_played = Some(Instant::now());
                }
            })
        {
            eprintln!("Could not start UI audio worker: {error}");
            set_enabled(false);
        }
        sender
    });
    if let Err(TrySendError::Disconnected(_)) = sender.try_send(cue) {
        eprintln!("Wii U UI audio worker stopped");
    }
}

pub fn set_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// Describes whether supplied original sounds cover all cues or use fallback tones.
pub fn source_status() -> String {
    let original = Cue::ALL
        .into_iter()
        .filter(|cue| cue_path(*cue).is_file())
        .count();
    if original == Cue::ALL.len() {
        "Local sound files: 4 of 4 cues".into()
    } else if original == 0 {
        "Generated tone approximations; add original WAV cues to the system-ui folder".into()
    } else {
        format!("Local sound files: {original} of 4 cues; others use generated tones")
    }
}

pub fn playback_available() -> bool {
    player().is_some()
}

fn cue_path(cue: Cue) -> PathBuf {
    if let Some(path) = std::env::var_os("WIIU_UI_ASSETS").filter(|directory| !directory.is_empty())
    {
        return PathBuf::from(path).join(cue.filename());
    }
    crate::settings::data_directory()
        .join("system-ui")
        .join(cue.filename())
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
    let generated = fallback_path(cue);
    if !generated.is_file() {
        if let Some(parent) = generated.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&generated, synthesize(cue))?;
    }
    Ok(generated)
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

fn player() -> Option<&'static Path> {
    PLAYER
        .get_or_init(|| {
            [
                "/run/current-system/sw/bin/pw-play",
                "/run/current-system/sw/bin/paplay",
                "/usr/bin/paplay",
                "/usr/bin/afplay",
            ]
            .into_iter()
            .map(PathBuf::from)
            .find(|path| path.is_file())
            .or_else(|| {
                std::env::var_os("PATH").and_then(|paths| {
                    std::env::split_paths(&paths)
                        .flat_map(|dir| ["pw-play", "paplay", "afplay"].map(|name| dir.join(name)))
                        .find(|path| path.is_file())
                })
            })
        })
        .as_deref()
}

fn play_blocking(cue: Cue) {
    let Some(player) = player() else {
        return;
    };
    let path = match wav_for(cue) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("Could not prepare Wii U UI sound: {error}");
            return;
        }
    };
    let mut child = match Command::new(player)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            eprintln!("Could not start UI audio player: {error}");
            return;
        }
    };
    if let Err(error) = wait_bounded(&mut child) {
        eprintln!("UI audio player stopped: {error}");
    }
}

fn wait_bounded(child: &mut Child) -> io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(status) = child.try_wait()? {
            return if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!(
                    "audio player exited with {status}"
                )))
            };
        }
        if Instant::now() >= deadline {
            child.kill()?;
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "playback exceeded 3 seconds",
            ));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn each_cue_uses_a_separate_original_and_fallback_name() {
        let originals = Cue::ALL.map(Cue::filename);
        let fallbacks = Cue::ALL.map(Cue::fallback_filename);
        assert_eq!(
            originals,
            ["navigate.wav", "confirm.wav", "back.wav", "startup.wav"]
        );
        assert_eq!(
            fallbacks,
            [
                "generated-navigate.wav",
                "generated-confirm.wav",
                "generated-back.wav",
                "generated-startup.wav",
            ]
        );
        assert_ne!(originals, fallbacks);
    }
}
