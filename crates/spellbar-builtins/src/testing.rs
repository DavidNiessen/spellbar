//! Helpers shared by the tests of several modules.

use std::collections::HashSet;

/// The glyph names the bar can draw, read from the glyph table of the UI package.
pub(crate) fn known_glyphs() -> HashSet<String> {
    let source = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../packages/ui/src/components/Glyph.tsx"
    ))
    .expect("Glyph.tsx");
    let start = source.find("const GLYPHS = {").expect("glyph table");
    let table = &source[start..];
    let table = &table[..table.find("} satisfies").expect("end of glyph table")];
    table
        .lines()
        .filter_map(|line| line.trim().split_once(':'))
        .map(|(name, _)| name.trim_matches('"').to_owned())
        .collect()
}
