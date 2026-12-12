# spellbar-emoji

The data and search engine behind Spellbar's "Search Emoji & Symbols" command (feature EMOJI-1).
It holds every Unicode emoji with English names and keywords plus a curated set of text
symbols, and finds them by name, keyword, typo or by pasting the emoji itself.

- Unicode Emoji 18.0: all 1,923 fully-qualified emoji (3,963 sequences with skin tones), with
  CLDR 49 short names and keywords, group, subgroup and the emoji version that introduced each.
- 410 text symbols that are not emoji: arrows, math, currency, punctuation, Greek letters,
  check marks and shapes, keyboard keys (`⌘ ⌥ ⌃ ⇧`), fractions, superscripts and subscripts.
- Skin tones, including a tone per person for two-person emoji (`🧑🏻‍🤝‍🧑🏿`, `🫱🏼‍🫲🏾`).
- Search takes a few microseconds to about 0.1 ms over the full set (see
  [Performance](#performance)); results are deterministic.
- No network access, at build time or at run time. The data is generated ahead of time and
  embedded.

```rust
use spellbar_emoji::{EmojiIndex, Group, MatchKind, SkinTone};

let index = EmojiIndex::global(); // built on first use, about 6 ms

let results = index.search("thumbs up", 64);
let thumbs = results[0].emoji;
assert_eq!(thumbs.glyph(), "👍");
assert_eq!(results[0].kind, MatchKind::Name);
assert_eq!(thumbs.with_skin_tone(SkinTone::Medium), "👍🏽");

// Pasting an emoji finds it; `glyph` is the exact variant that was pasted.
let pasted = index.search("👍🏽", 1);
assert_eq!((pasted[0].emoji.glyph(), pasted[0].glyph), ("👍", "👍🏽"));

// Browsing without a query.
for (group, emoji) in index.by_group() {
    println!("{group}: {} items", emoji.len());
}
```

## API

| Item | Purpose |
| --- | --- |
| `EmojiIndex::global() -> &'static EmojiIndex` | The shared index, built lazily on first use |
| `EmojiIndex::search(&self, query, limit) -> Vec<Match>` | Ranked search, best first |
| `EmojiIndex::search_filtered(&self, query, limit, filter)` | The same, skipping emoji the filter rejects (for example emoji newer than the system font) |
| `EmojiIndex::by_group()`, `group(Group)`, `all()` | Browsing in display order |
| `EmojiIndex::get(glyph) -> Option<&Emoji>` | Lookup by any sequence, tone variants and missing `U+FE0F` included |
| `Emoji` | `glyph()`, `name()`, `keywords()`, `group()`, `subgroup()`, `version()`, `is_emoji()` |
| `Emoji::with_skin_tone(SkinTone)`, `with_skin_tones(first, second)`, `skin_tone_variants()`, `skin_tone_support()` | Skin tone variants, falling back to the default glyph |
| `Match` | `emoji`, the matched `glyph` (a pasted tone variant), `kind` (`MatchKind`), the matched `keyword` |
| `SkinTone` | `Default`, `Light`, `MediumLight`, `Medium`, `MediumDark`, `Dark` |
| `Group` | The nine emoji groups of `emoji-test.txt`, then `TextSymbols` |

### Ranking

Every query is trimmed, normalised (NFKC, so full-width letters work), lower-cased, stripped of
accents and apostrophes, and punctuation becomes spaces: `Flag: Côte d’Ivoire`,
`flag cote divoire` and `FLAG-COTE-DIVOIRE` are the same query. Results are ranked by how they
matched (`MatchKind`, best first):

1. `Glyph`: the query is the emoji or symbol, or one of its skin tone variants.
2. `Name`: the whole name (`thumbs up`, `flag germany`).
3. `WholeWords`: the query is a CLDR keyword (`+1` finds 👍, `car` finds 🚗), or every query
   word is a whole word of the name or keywords, in any order (`japan`, `heart red`).
4. `NamePrefix`: the name starts with the query but the match ends inside a word (`sun` finds
   `sunset`).
5. `NameWords`: every query word starts a word of the name, in any order (`germ`,
   `tech wom`).
6. `KeywordPrefix`: every query word starts a word of the name or keywords.
7. `Fuzzy`: every query word of two or more characters matches one word of the name or
   keywords as a close subsequence, scored with `nucleo-matcher` (`thmbs`, `germny`,
   `wmn tech`). Only tried while the better kinds leave room below the limit.

Within a kind, commonly used emoji come first (a short curated list in `src/popular.rs`,
informed by the emoji frequency data the Unicode Consortium publishes), then matches in the
name before matches only in the keywords, then names with fewer words, then shorter names;
fuzzy matches rank by score. Remaining ties follow CLDR order. This makes `heart` find ❤️
first rather than every emoji with "heart" among its keywords. The app's own history
(frecency, pins) then reorders results for each user.

### Skin tones

`SkinToneSupport` says what an emoji supports: `None`, `Uniform` (one person or hand: five
variants) or `PerPerson` (two people or hands: 25 variants, each person with their own tone).
`with_skin_tone` applies one tone to the whole emoji; `with_skin_tones` takes one per person,
and applies a single non-default tone to both people since Unicode defines no half-toned
sequences. Emoji without variants return their default glyph.

### Features

- `serde`: `Serialize` for `Emoji`, `Match`, `MatchKind`, `Group`, `SkinToneSupport` and
  `EmojiVersion` (camelCase), and `Serialize`/`Deserialize` for `SkinTone`.
- `specta`: `specta::Type` for the same types, for the generated TypeScript bindings. Implies
  `serde`.

## Data

`data/emoji.tsv` is generated by `tools/generate.mjs` (Node.js 22 or later, no packages) from:

| Source | Version | Used for |
| --- | --- | --- |
| `emoji-test.txt` | Emoji 18.0 | Sequences, qualification, order, groups, subgroups, emoji versions, skin tone variants |
| CLDR `annotations` and `annotationsDerived` (English, [cldr-json](https://github.com/unicode-org/cldr-json)) | 49.0.0 | Names and keywords |
| `UnicodeData.txt` | 18.0.0 | Names of text symbols that CLDR does not annotate, and extra keywords |
| `tools/symbols.txt` | curated | Which text symbols to include, with names and keywords |

The generator tries `unicode.org` first and falls back to the Unicode Consortium's own
GitHub repositories. To update, change the versions at the top of the script, run it, review
the diff and run the tests:

```sh
node crates/spellbar-emoji/tools/generate.mjs --sources /tmp/emoji-sources
cargo test -p spellbar-emoji
```

`--sources` keeps the downloaded files so that later runs work offline. The generator fails
on anything unexpected: a curated symbol that is an emoji, a variant without a base, a
missing name, an incomplete set of skin tones.

The file is plain text so that updates review well: one record per line with glyph, name,
emoji version, keywords and skin tone variants (format documented in `src/data.rs`). It is
184 KB and embedded with `include_str!`; decoding borrows every string from it.

### Size

| | |
| --- | --- |
| Data file | 184 KB (56 KB gzipped) |
| Release binary (LTO, stripped), next to code that already links `nucleo-matcher` and `unicode-normalization` | +243 KB |
| Heap after building the index | about 1.8 MB |
| Building the index (on first use) | about 6 ms |

## Performance

`cargo bench -p spellbar-emoji` runs criterion over typical queries with a limit of 64 and
prints p50/p95/p99 latency. On a shared 4-core Linux container:

| Query | p50 | p95 |
| --- | --- | --- |
| `a` | 42 µs | 70 µs |
| `he` | 25 µs | 39 µs |
| `heart` | 53 µs | 73 µs |
| `smile` | 36 µs | 50 µs |
| `thumbs up` | 8 µs | 9 µs |
| `flag germany` | 9 µs | 13 µs |
| `woman tech` | 14 µs | 18 µs |
| `thmbs` (fuzzy) | 13 µs | 14 µs |
| `hert` (fuzzy) | 57 µs | 78 µs |
| `👍🏽` | 3 µs | 3 µs |
| `arrow` | 18 µs | 27 µs |
| `xqzv` (no match) | 3 µs | 3 µs |

A test guards against regressions in optimised builds (`cargo test --release`): p95 must stay
under 1 ms.

## License

The code is MIT, like the rest of Spellbar. The generated data is derived from Unicode data
files and distributed under the Unicode License v3; see [LICENSE-UNICODE](LICENSE-UNICODE).
