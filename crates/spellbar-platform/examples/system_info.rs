//! Prints the system commands this machine offers, the current appearance and what the trash
//! holds. It only reads: no command is run.
//!
//! ```sh
//! cargo run -p spellbar-platform --example system_info
//! ```

use std::time::Instant;

use spellbar_platform::system;

fn main() {
    let started = Instant::now();
    let commands = system::available();
    let elapsed = started.elapsed();

    println!("Available system commands ({elapsed:.1?}):");
    for info in &commands {
        let confirm = if info.needs_confirmation {
            "  [confirm]"
        } else {
            ""
        };
        println!(
            "  {:<18} {:<18} icon {:<11} {}{confirm}",
            info.id, info.title, info.icon, info.subtitle
        );
        println!("  {:<18} keywords: {}", "", info.keywords.join(", "));
    }
    let missing: Vec<&str> = system::SystemCommand::ALL
        .into_iter()
        .filter(|command| !commands.iter().any(|info| info.command == *command))
        .map(system::SystemCommand::id)
        .collect();
    if !missing.is_empty() {
        println!("Not available here: {}", missing.join(", "));
    }

    println!();
    match system::appearance() {
        Ok(appearance) => println!("Appearance: {appearance:?}"),
        Err(err) => println!("Appearance: unknown ({err})"),
    }

    let started = Instant::now();
    match system::trash_info() {
        Ok(info) => {
            let size = info
                .bytes
                .map_or_else(|| "unknown size".to_owned(), format_bytes);
            println!(
                "Trash: {} items, {size} ({:.1?})",
                info.items,
                started.elapsed()
            );
        }
        Err(err) => println!("Trash: unknown ({err})"),
    }
}

#[allow(clippy::cast_precision_loss, reason = "display only")]
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}
