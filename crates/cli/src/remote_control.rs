use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use remote::{Remote, Screen, Step};

fn connect(console: &str) -> Result<Remote, String> {
    Remote::connect(&remote::address(console)).map_err(|error| error.to_string())
}

pub fn screenshot(console: &str, screen: Screen, file: &Path) -> Result<(), String> {
    let image = connect(console)?
        .screenshot(screen)
        .map_err(|error| format!("screenshot: {error}"))?;
    let png = image.png().map_err(|error| format!("PNG: {error}"))?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(file)
        .and_then(|mut output| output.write_all(&png))
        .map_err(|error| format!("{}: {error}", file.display()))?;
    println!(
        "{}x{} pixels in {}",
        image.width,
        image.height,
        file.display()
    );
    Ok(())
}

pub fn input(console: &str, steps: &[Step]) -> Result<(), String> {
    let result = connect(console)?
        .input(steps)
        .map_err(|error| format!("input: {error}"))?;
    println!(
        "the program read {} samples with this input",
        result.samples
    );
    Ok(())
}
