//! Writes the tiny random-weights test model, for trying the app without downloading one:
//! `cargo run -p spellbar-ai-host --example tiny-model -- /path/to/tiny.gguf`.

#[path = "../tests/support/tiny_gguf.rs"]
mod tiny_gguf;

fn main() -> std::io::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .unwrap_or_else(|| "spellbar-tiny.gguf".into());
    tiny_gguf::write(std::path::Path::new(&path))?;
    println!("{}", std::path::Path::new(&path).display());
    Ok(())
}
