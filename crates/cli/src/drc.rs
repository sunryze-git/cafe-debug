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
