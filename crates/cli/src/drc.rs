use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use protocol::{Client, DrcPairCode, Error, ErrorCode};

fn describe(action: &str, error: Error) -> String {
    match error {
        Error::Agent(ErrorCode::UnknownType) => {
            format!("{action}: this agent needs an updated toolkit MochaPayload")
        }
        error => format!("{action}: {error}"),
    }
}

fn print_code(code: &DrcPairCode) {
    match code.symbols() {
        Some(symbols) => println!("PIN: {:04} ({})", code.code, symbols.join(", ")),
        None => println!("PIN: {:04}", code.code),
    }
    println!("WPS PIN: {}", code.wps_pin());
    let mac: Vec<String> = code.mac.iter().map(|byte| format!("{byte:02x}")).collect();
    println!("DRH MAC: {}", mac.join(":"));
}

pub fn start(client: &mut Client, slot: u32, seconds: u32) -> Result<(), String> {
    if slot == 0 {
        eprintln!(
            "cafe-debug: slot 0 is the main GamePad's. A device that pairs now replaces its \
registration, and that GamePad has to be synced again."
        );
    }
    let code = client
        .start_drc_pairing(slot, seconds)
        .map_err(|error| describe("drc pair start", error))?;
    print_code(&code);
    println!("Pairing window open for GamePad slot {slot} (DRC{slot}) for {seconds} s.");
    Ok(())
}

pub fn stop(client: &mut Client) -> Result<(), String> {
    client
        .stop_drc_pairing()
        .map_err(|error| describe("drc pair stop", error))?;
    println!("Pairing window closed.");
    Ok(())
}

pub fn status(client: &mut Client) -> Result<(), String> {
    let pairing = client
        .drc_pairing_status()
        .map_err(|error| describe("drc pair status", error))?;
    let wps = match pairing.wps {
        0 => " (no pairing window)",
        1 => " (pairing window open)",
        2 => " (pairing)",
        _ => "",
    };
    println!("WPS status: {}{wps}", pairing.wps);
    println!("GamePads the DRH serves: {}", pairing.drcs);
    print_code(&pairing.code);
    Ok(())
}

/// How the key maps to the 256-bit WPA2 PSK
fn key_format(key: &[u8]) -> String {
    if key.len() == 64 && key.iter().all(u8::is_ascii_hexdigit) {
        "64 hex digits, the PSK itself".into()
    } else if (8..=63).contains(&key.len()) && key.iter().all(|byte| (0x20..0x7f).contains(byte)) {
        format!(
            "a passphrase of {} characters; the PSK is PBKDF2-HMAC-SHA1(passphrase, network name, \
4096 rounds, 32 bytes)",
            key.len()
        )
    } else {
        format!("{} bytes in an unknown format", key.len())
    }
}

fn write_key(path: &Path, key: &[u8]) -> Result<(), String> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options
        .open(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    file.write_all(key)
        .and_then(|()| file.write_all(b"\n"))
        .map_err(|error| format!("{}: {error}", path.display()))
}

pub fn network(client: &mut Client, out: Option<&Path>) -> Result<(), String> {
    let settings = client
        .drc_wlan_settings()
        .map_err(|error| describe("drc network", error))?;
    let (Some(name), Some(key)) = (settings.network_name(), settings.network_key()) else {
        return Err(
            "drc network: the DRH reported a network name or key longer than its field".into(),
        );
    };
    println!("Network name: {}", name.escape_ascii());
    println!("Channel: {}", settings.channel());
    println!(
        "Authentication method: {}, encryption method: {}",
        settings.authentication_method(),
        settings.encryption_method()
    );
    println!("Network key: {}", key_format(key));
    match out {
        _ if key.is_empty() => return Err("drc network: the DRH holds no network key".into()),
        Some(path) => {
            write_key(path, key)?;
            println!("Network key written to {}", path.display());
        }
        None => println!("Network key not shown; pass --out FILE to write it to a new file."),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_formats() {
        assert_eq!(key_format(&[b'0'; 64]), "64 hex digits, the PSK itself");
        assert!(key_format(b"password").starts_with("a passphrase of 8 characters"));
        assert_eq!(key_format(&[b'g'; 64]), "64 bytes in an unknown format");
        assert_eq!(key_format(b"short"), "5 bytes in an unknown format");
        assert_eq!(key_format(&[0; 12]), "12 bytes in an unknown format");
    }

    #[test]
    fn key_file_is_new_and_private() {
        let directory = std::env::temp_dir().join(format!("cafe-debug-key-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("key");
        let _ = std::fs::remove_file(&path);
        write_key(&path, b"abc").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert!(write_key(&path, b"other").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"abc\n");
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
