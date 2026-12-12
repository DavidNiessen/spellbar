//! The index on disk, so that a restart does not crawl everything again.
//!
//! One binary file: a header (magic, format version, the fingerprint of the preferences and
//! ignore file it was built with, counts), the nodes as fixed-size little-endian records, the
//! text buffer, the folder stamps, and a BLAKE3 hash of everything before it. Deleted nodes are
//! compacted away first. It is written to a temporary file that is renamed over the old one,
//! so a crash leaves the previous index; a file that does not check out is ignored and the
//! index is crawled again.

use std::fs;
use std::io::{self, BufWriter, Write as _};
use std::path::Path;

use crate::tree::{Node, Tree};

const MAGIC: &[u8; 8] = b"GLNTOIDX";
const VERSION: u32 = 1;
const NODE_BYTES: usize = 20;
const HEADER_BYTES: usize = 8 + 4 + 32 + 8 * 3;
const HASH_BYTES: usize = 32;

/// Writes `tree` to `path`, replacing it atomically.
pub(crate) fn save(path: &Path, tree: &Tree, fingerprint: &[u8; 32]) -> io::Result<u64> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let written = (|| {
        let file = fs::File::create(&temp)?;
        let mut out = HashingWriter {
            inner: BufWriter::with_capacity(1 << 20, file),
            hasher: blake3::Hasher::new(),
            written: 0,
        };
        out.write_all(MAGIC)?;
        out.write_all(&VERSION.to_le_bytes())?;
        out.write_all(fingerprint)?;
        for count in [tree.nodes.len(), tree.text.len(), tree.stamps.len()] {
            out.write_all(&(count as u64).to_le_bytes())?;
        }
        for node in &tree.nodes {
            let mut record = [0u8; NODE_BYTES];
            record[0..4].copy_from_slice(&node.parent.to_le_bytes());
            record[4..8].copy_from_slice(&node.first_child.to_le_bytes());
            record[8..12].copy_from_slice(&node.next_sibling.to_le_bytes());
            record[12..16].copy_from_slice(&node.text.to_le_bytes());
            record[16..18].copy_from_slice(&node.len.to_le_bytes());
            record[18] = node.flags;
            record[19] = node.kind;
            out.write_all(&record)?;
        }
        out.write_all(&tree.text)?;
        let mut stamps: Vec<(u32, u64)> = tree.stamps.iter().map(|(&k, &v)| (k, v)).collect();
        stamps.sort_unstable();
        for (node, stamp) in stamps {
            out.write_all(&node.to_le_bytes())?;
            out.write_all(&stamp.to_le_bytes())?;
        }
        let hash = out.hasher.finalize();
        let mut inner = out.inner;
        inner.write_all(hash.as_bytes())?;
        let file = inner.into_inner().map_err(io::IntoInnerError::into_error)?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        Ok(out.written + HASH_BYTES as u64)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    }
    written
}

/// Reads an index written by [`save`] with the same fingerprint. `Ok(None)` when there is
/// none, it was built with other preferences or another format, or it is damaged.
pub(crate) fn load(path: &Path, fingerprint: &[u8; 32]) -> io::Result<Option<Tree>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    Ok(parse(&bytes, fingerprint))
}

fn parse(bytes: &[u8], fingerprint: &[u8; 32]) -> Option<Tree> {
    let body_len = bytes.len().checked_sub(HASH_BYTES)?;
    let (body, hash) = bytes.split_at(body_len);
    if body.len() < HEADER_BYTES || &body[..8] != MAGIC {
        return None;
    }
    if u32::from_le_bytes(body[8..12].try_into().ok()?) != VERSION {
        log::info!("the file index on disk has an older format");
        return None;
    }
    if &body[12..44] != fingerprint {
        log::info!("the file index on disk was built with other preferences");
        return None;
    }
    if blake3::hash(body).as_bytes() != hash {
        log::warn!("the file index on disk is damaged");
        return None;
    }
    let count = |at: usize| -> Option<usize> {
        usize::try_from(u64::from_le_bytes(body.get(at..at + 8)?.try_into().ok()?)).ok()
    };
    let (nodes, text, stamps) = (count(44)?, count(52)?, count(60)?);
    let mut at = HEADER_BYTES;
    let mut take = |len: usize| -> Option<&[u8]> {
        let slice = body.get(at..at.checked_add(len)?)?;
        at += len;
        Some(slice)
    };
    let node_bytes = take(nodes.checked_mul(NODE_BYTES)?)?;
    let text = take(text)?.to_vec();
    let stamp_bytes = take(stamps.checked_mul(12)?)?;
    if at != body.len() {
        return None;
    }
    let u32_at = |record: &[u8], at: usize| {
        u32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]])
    };
    let mut tree = Tree {
        nodes: Vec::with_capacity(nodes),
        text,
        ..Tree::default()
    };
    for record in node_bytes.chunks_exact(NODE_BYTES) {
        tree.nodes.push(Node {
            parent: u32_at(record, 0),
            first_child: u32_at(record, 4),
            next_sibling: u32_at(record, 8),
            text: u32_at(record, 12),
            len: u16::from_le_bytes([record[16], record[17]]),
            flags: record[18],
            kind: record[19],
        });
    }
    tree.stamps = stamp_bytes
        .chunks_exact(12)
        .map(|record| {
            let stamp = u64::from_le_bytes(record[4..12].try_into().unwrap_or_default());
            (u32_at(record, 0), stamp)
        })
        .collect();
    tree.deleted = tree
        .nodes
        .iter()
        .filter(|node| node.is(crate::tree::flags::DELETED))
        .count();
    valid(&tree).then_some(tree)
}

/// Checks the links and offsets of a loaded tree, so a bad file cannot make queries panic.
fn valid(tree: &Tree) -> bool {
    let count = tree.nodes.len();
    let link_ok = |id: u32| id == crate::tree::NONE || (id as usize) < count;
    let mut previous_text = 0;
    tree.nodes.iter().enumerate().all(|(index, node)| {
        let text = node.text as usize;
        let ok = link_ok(node.parent)
            && (node.parent == crate::tree::NONE || (node.parent as usize) < index)
            && link_ok(node.first_child)
            && link_ok(node.next_sibling)
            && text >= previous_text
            && text + usize::from(node.len) < tree.text.len();
        previous_text = text;
        ok
    }) && tree.stamps.keys().all(|&id| (id as usize) < count)
}

/// Hashes what it writes.
struct HashingWriter<W> {
    inner: W,
    hasher: blake3::Hasher,
    written: u64,
}

impl<W: io::Write> io::Write for HashingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn tree() -> Tree {
        let mut tree = Tree::default();
        let root = tree.add_root(Path::new("/home/u")).expect("root");
        let docs = tree.add(root, b"Docs", true).expect("docs");
        tree.add(docs, b"a.txt", false).expect("file");
        tree.stamps.insert(root, 1);
        tree.stamps.insert(docs, u64::MAX);
        tree
    }

    #[test]
    fn round_trips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("index.bin");
        let tree = tree();
        let size = save(&path, &tree, &[7; 32]).expect("save");
        assert_eq!(size, fs::metadata(&path).expect("meta").len());
        let loaded = load(&path, &[7; 32]).expect("load").expect("tree");
        assert_eq!(loaded.nodes, tree.nodes);
        assert_eq!(loaded.text, tree.text);
        assert_eq!(loaded.stamps, tree.stamps);
        assert_eq!(
            loaded.path(2),
            Path::new("/home/u/Docs/a.txt"),
            "links survive"
        );
    }

    #[test]
    fn rejects_other_fingerprints_damage_and_missing_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("index.bin");
        assert!(load(&path, &[7; 32]).expect("missing is fine").is_none());
        save(&path, &tree(), &[7; 32]).expect("save");
        assert!(load(&path, &[8; 32]).expect("load").is_none());
        let mut bytes = fs::read(&path).expect("read");
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xff;
        fs::write(&path, &bytes).expect("write");
        assert!(load(&path, &[7; 32]).expect("load").is_none());
        fs::write(&path, b"short").expect("write");
        assert!(load(&path, &[7; 32]).expect("load").is_none());
    }

    #[test]
    fn rejects_bad_links_even_with_a_valid_hash() {
        let mut tree = tree();
        tree.nodes[2].parent = 99;
        assert!(!valid(&tree));
        let mut tree = self::tree();
        tree.nodes[1].text = 1000;
        assert!(!valid(&tree));
        assert!(valid(&self::tree()));
    }
}
