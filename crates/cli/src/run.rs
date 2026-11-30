use runner::{RunControl, RunOptions};

/// CLI presentation for the shared runner engine.
pub fn run(console: &str, options: RunOptions) -> Result<u8, String> {
    let result = runner::execute(console, options, RunControl::default())?;
    println!(
        "outcome: {:?}\nresults: {}",
        result.outcome,
        result.out.display()
    );

    if let Some(error) = result.error {
        eprintln!("{error}");
    }

    Ok(result.exit_code)
}
