//! Explicit network qualification. Never starts a panel or modifies user Faces.
#[cfg(feature = "network")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = std::env::args_os()
        .nth(1)
        .ok_or("Pass an isolated empty cache directory")?;
    let catalog = lumi_community::Catalog::new(std::path::PathBuf::from(root));
    let (record, message) = catalog.refresh(&mut lumi_community::https::Https::default())?;
    println!(
        "{message}\n{}",
        serde_json::to_string_pretty(&record.as_value())?
    );
    Ok(())
}
#[cfg(not(feature = "network"))]
fn main() {
    eprintln!("This qualification example requires --features network");
}
