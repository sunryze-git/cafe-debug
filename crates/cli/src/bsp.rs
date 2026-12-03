use protocol::{BspAttribute, BspLedState, BspLedStatus, Client, DrhReset};

pub fn list() -> Result<(), String> {
    println!("BSP attributes (fixed catalog, values are raw bytes):");

    for attribute in BspAttribute::ALL {
        println!(
            "{:2}  {:24} {:3} bytes  {}",
            attribute.id(),
            attribute.name(),
            attribute.size(),
            attribute.entity()
        );
    }

    Ok(())
}

pub fn read(client: &mut Client, attribute: BspAttribute) -> Result<(), String> {
    let bytes = client
        .read_bsp(attribute)
        .map_err(|error| format!("BSP read {}: {error}", attribute.name()))?;
    let hex = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    println!("{} ({} bytes): {}", attribute.entity(), bytes.len(), hex);
    Ok(())
}

pub fn pulse(client: &mut Client, color: u32, duration_ms: u32) -> Result<(), String> {
    let ticket = client
        .pulse_led(color, duration_ms)
        .map_err(|error| format!("LED pulse: {error}"))?;
    println!("LED pulse queued with ticket {ticket}. Check `bsp led status` for progress.");

    if duration_ms == 0 {
        println!("It holds until `bsp led restore {ticket}` or a crash.");
    }

    Ok(())
}

pub fn restore(client: &mut Client, ticket: u32) -> Result<(), String> {
    client
        .restore_led(ticket)
        .map_err(|error| format!("LED restore: {error}"))?;
    println!("LED restore requested for ticket {ticket}. Check `bsp led status` for progress.");
    Ok(())
}

pub fn drh(client: &mut Client, mode: DrhReset) -> Result<(), String> {
    client
        .reset_drh(mode)
        .map_err(|error| format!("DRH reset: {error}"))?;
    println!(
        "{}",
        match mode {
            DrhReset::Reset => "DRH reset requested.",
            DrhReset::Hold => "DRH held in reset until `bsp drh release` or `bsp drh reset`.",
            DrhReset::Release => "DRH reset line released.",
        }
    );
    Ok(())
}

pub fn fan(client: &mut Client, mode: u32) -> Result<(), String> {
    client
        .set_fan_mode(mode)
        .map_err(|error| format!("fan mode: {error}"))?;
    println!("Fan control set to {mode} until the next change or restart.");
    Ok(())
}

pub fn status(client: &mut Client) -> Result<(), String> {
    let status = client
        .bsp_led_status()
        .map_err(|error| format!("LED pulse status: {error}"))?;
    print_status(status);
    Ok(())
}

fn print_status(status: BspLedStatus) {
    let state = match status.state {
        BspLedState::Idle => "idle",
        BspLedState::Queued => "queued",
        BspLedState::Active => "active",
        BspLedState::Restored => "restored",
        BspLedState::Failed => "failed",
        BspLedState::Cancelled => "cancelled",
    };

    println!("ticket: {}", status.ticket);
    println!("state: {state}");
    println!("error: {} ({:#010x})", status.error, status.error as u32);
    println!("color: {:#010x}", status.color);
    println!("original: {:#010x}", status.original);
    println!("duration: {} ms", status.duration_ms);
}
