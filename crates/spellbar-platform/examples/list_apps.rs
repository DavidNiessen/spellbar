//! Prints the installed applications and how long discovery takes.
//!
//! ```sh
//! cargo run -p spellbar-platform --example list_apps --release [-- --icons]
//! ```
//!
//! With `--icons`, also loads every icon at 64 px and reports how long that takes.

use std::time::Instant;

use spellbar_platform::apps;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let with_icons = std::env::args().any(|arg| arg == "--icons");

    let started = Instant::now();
    let entries = apps::discover()?;
    let cold = started.elapsed();

    let started = Instant::now();
    let again = apps::discover()?;
    let warm = started.elapsed();
    assert_eq!(entries.len(), again.len());

    for entry in &entries {
        println!(
            "{:<40} {:<12} {}",
            entry.name,
            format!("{:?}", entry.kind),
            entry.id
        );
        if !entry.keywords.is_empty() {
            println!("{:<40} keywords: {}", "", entry.keywords.join(", "));
        }
    }
    println!();
    println!(
        "{} applications; first scan {cold:.1?}, second scan {warm:.1?}",
        entries.len()
    );

    if with_icons {
        let started = Instant::now();
        let (mut found, mut missing, mut failed) = (0, 0, 0);
        for entry in &entries {
            match apps::load_icon(&entry.icon, 64) {
                Ok(Some(_)) => found += 1,
                Ok(None) => missing += 1,
                Err(err) => {
                    failed += 1;
                    eprintln!("{}: {err}", entry.name);
                }
            }
        }
        println!(
            "icons: {found} loaded, {missing} missing, {failed} failed in {:.1?}",
            started.elapsed()
        );
    }
    Ok(())
}
