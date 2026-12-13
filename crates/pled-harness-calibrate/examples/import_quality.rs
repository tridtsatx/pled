//! Offline: import_quality < snapshot.json > quality.toml. Replace only the quality section.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let snapshot = std::io::read_to_string(std::io::stdin().lock())?;
    print!(
        "{}",
        pled_harness_calibrate::quality::import::import(&snapshot)?
    );
    Ok(())
}
