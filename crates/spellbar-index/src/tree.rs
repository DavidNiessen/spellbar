//! The index in memory: every indexed file and folder as a fixed-size node, and their names in
//! one text buffer.
//!
//! A node takes 20 bytes: its parent, first child and next sibling (so folders list their
//! entries and paths resolve without hash maps), the offset of its name in [`Tree::text`], the
//! name's length, flags and its [`FileKind`]. Names are stored folded (see
//! [`fold`](crate::text::fold)) and NUL-terminated, followed by the original name when it
//! differs (upper case, accents), so a query scans one contiguous buffer. Nodes are only
//! appended, so a parent always comes before its children and names are in node order; deleted
//! nodes stay as tombstones until [`Tree::compact`] drops them.
//!
//! A root node's name is the root's full path. It is never matched.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use spellbar_platform::files::FileKind;

use crate::text::{fold, name_bytes, os_name};

/// No node: the parent of roots, the end of a sibling list.
pub(crate) const NONE: u32 = u32::MAX;

/// Node flags.
pub(crate) mod flags {
    /// A folder.
    pub(crate) const DIR: u8 = 1;
    /// Removed; skipped by every query, dropped by compaction.
    pub(crate) const DELETED: u8 = 1 << 1;
    /// A root: its name is a full path.
    pub(crate) const ROOT: u8 = 1 << 2;
    /// The original name follows the folded one in the text buffer.
    pub(crate) const ORIGINAL: u8 = 1 << 3;
    /// The folder has a `.gitignore` or `.ignore` file.
    pub(crate) const IGNORE_FILES: u8 = 1 << 4;
    /// The folder has a `.git` entry: the top of a repository.
    pub(crate) const REPO: u8 = 1 << 5;
}

/// One indexed file or folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Node {
    pub(crate) parent: u32,
    pub(crate) first_child: u32,
    pub(crate) next_sibling: u32,
    /// Offset of the folded name in the text buffer.
    pub(crate) text: u32,
    /// Length of the folded name in bytes.
    pub(crate) len: u16,
    pub(crate) flags: u8,
    /// [`FileKind::index`].
    pub(crate) kind: u8,
}

impl Node {
    pub(crate) fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// Neither deleted nor a root: a node queries may return.
    pub(crate) fn is_searchable(&self) -> bool {
        self.flags & (flags::DELETED | flags::ROOT) == 0
    }
}

/// The index in memory.
#[derive(Debug, Default, Clone)]
pub(crate) struct Tree {
    pub(crate) nodes: Vec<Node>,
    /// Folded names, each followed by NUL, then the original name and NUL when it differs.
    pub(crate) text: Vec<u8>,
    /// When each folder was last read, see [`crate::crawl`]; only folders.
    pub(crate) stamps: HashMap<u32, u64>,
    /// Deleted nodes, which compaction would drop.
    pub(crate) deleted: usize,
}

impl Tree {
    /// Nodes that are not deleted, roots included.
    pub(crate) fn live(&self) -> usize {
        self.nodes.len() - self.deleted
    }

    /// Bytes of memory the tree holds, roughly.
    pub(crate) fn memory(&self) -> usize {
        self.nodes.capacity() * size_of::<Node>()
            + self.text.capacity()
            + self.stamps.capacity() * (size_of::<(u32, u64)>() + 1)
    }

    pub(crate) fn node(&self, id: u32) -> &Node {
        &self.nodes[id as usize]
    }

    /// The live root nodes.
    pub(crate) fn roots(&self) -> impl Iterator<Item = u32> + '_ {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.is(flags::ROOT) && !node.is(flags::DELETED))
            .map(|(id, _)| id_of(id))
    }

    /// The root node for `path`, if it is a root.
    pub(crate) fn root(&self, path: &Path) -> Option<u32> {
        let bytes = name_bytes(path.as_os_str())?;
        self.roots().find(|&root| self.name(root) == &*bytes)
    }

    /// Adds a root folder. Its name is the full path.
    pub(crate) fn add_root(&mut self, path: &Path) -> Option<u32> {
        let bytes = name_bytes(path.as_os_str())?.into_owned();
        self.push(NONE, &bytes, flags::DIR | flags::ROOT, FileKind::Folder)
    }

    /// Adds an entry named `name` to folder `parent`. `None` for names the index cannot store.
    pub(crate) fn add(&mut self, parent: u32, name: &[u8], is_dir: bool) -> Option<u32> {
        let kind = if is_dir {
            FileKind::Folder
        } else {
            FileKind::guess(Path::new(&os_name(name)), false)
        };
        self.push(parent, name, if is_dir { flags::DIR } else { 0 }, kind)
    }

    fn push(&mut self, parent: u32, name: &[u8], node_flags: u8, kind: FileKind) -> Option<u32> {
        let id = u32::try_from(self.nodes.len())
            .ok()
            .filter(|&id| id != NONE)?;
        let display = String::from_utf8_lossy(name);
        let folded = fold(&display);
        let len = u16::try_from(folded.len()).ok()?;
        let text = u32::try_from(self.text.len()).ok()?;
        let mut node_flags = node_flags;
        self.text.extend_from_slice(folded.as_bytes());
        self.text.push(0);
        if folded.as_bytes() != name {
            node_flags |= flags::ORIGINAL;
            self.text.extend_from_slice(name);
            self.text.push(0);
        }
        let next_sibling = if parent == NONE {
            NONE
        } else {
            std::mem::replace(&mut self.nodes[parent as usize].first_child, id)
        };
        self.nodes.push(Node {
            parent,
            first_child: NONE,
            next_sibling,
            text,
            len,
            flags: node_flags,
            kind: kind.index(),
        });
        Some(id)
    }

    /// Removes a node and everything below it.
    pub(crate) fn remove(&mut self, id: u32) {
        let node = self.nodes[id as usize];
        if node.is(flags::DELETED) {
            return;
        }
        if node.parent != NONE {
            let parent = node.parent as usize;
            if self.nodes[parent].first_child == id {
                self.nodes[parent].first_child = node.next_sibling;
            } else {
                let mut prev = self.nodes[parent].first_child;
                while prev != NONE {
                    let next = self.nodes[prev as usize].next_sibling;
                    if next == id {
                        self.nodes[prev as usize].next_sibling = node.next_sibling;
                        break;
                    }
                    prev = next;
                }
            }
        }
        let mut pending = vec![id];
        while let Some(current) = pending.pop() {
            let node = &mut self.nodes[current as usize];
            node.flags |= flags::DELETED;
            let mut child = std::mem::replace(&mut node.first_child, NONE);
            self.deleted += 1;
            self.stamps.remove(&current);
            while child != NONE {
                pending.push(child);
                child = self.nodes[child as usize].next_sibling;
            }
        }
    }

    /// The entries of a folder.
    pub(crate) fn children(&self, id: u32) -> Children<'_> {
        Children {
            tree: self,
            next: self.nodes[id as usize].first_child,
        }
    }

    /// The folded name.
    pub(crate) fn folded(&self, id: u32) -> &[u8] {
        let node = &self.nodes[id as usize];
        let start = node.text as usize;
        &self.text[start..start + usize::from(node.len)]
    }

    /// The original name, as stored by [`name_bytes`].
    pub(crate) fn name(&self, id: u32) -> &[u8] {
        let node = &self.nodes[id as usize];
        if !node.is(flags::ORIGINAL) {
            return self.folded(id);
        }
        let start = node.text as usize + usize::from(node.len) + 1;
        let end = memchr::memchr(0, &self.text[start..]).map_or(self.text.len(), |n| start + n);
        &self.text[start..end]
    }

    /// The child of folder `id` named `name`.
    pub(crate) fn find_child(&self, id: u32, name: &[u8]) -> Option<u32> {
        self.children(id).find(|&child| self.name(child) == name)
    }

    /// The full path of a node.
    pub(crate) fn path(&self, id: u32) -> PathBuf {
        let mut chain = Vec::new();
        let mut current = id;
        while current != NONE {
            chain.push(current);
            current = self.nodes[current as usize].parent;
        }
        let mut path = PathBuf::new();
        for node in chain.iter().rev() {
            path.push(os_name(self.name(*node)));
        }
        path
    }

    /// Folders between the node and its root, the node's own depth: 0 for a root's entries.
    pub(crate) fn depth(&self, id: u32) -> u32 {
        let mut depth = 0;
        let mut current = self.nodes[id as usize].parent;
        while current != NONE && !self.nodes[current as usize].is(flags::ROOT) {
            depth += 1;
            current = self.nodes[current as usize].parent;
        }
        depth
    }

    /// The live node at `path`, found from the root it is under.
    pub(crate) fn lookup(&self, path: &Path) -> Option<u32> {
        let (root, rest) = self
            .roots()
            .filter_map(|root| {
                let root_path = Path::new(os_name(self.name(root)).as_os_str()).to_path_buf();
                let rest = path.strip_prefix(&root_path).ok()?.to_path_buf();
                Some((root, root_path.as_os_str().len(), rest))
            })
            .max_by_key(|(_, len, _)| *len)
            .map(|(root, _, rest)| (root, rest))?;
        let mut current = root;
        for component in rest.components() {
            let name = name_bytes(component.as_os_str())?;
            current = self.find_child(current, &name)?;
        }
        Some(current)
    }

    /// Drops deleted nodes and the text they used. Node IDs change.
    pub(crate) fn compact(&mut self) {
        if self.deleted == 0 {
            return;
        }
        let mut remap = vec![NONE; self.nodes.len()];
        let mut nodes = Vec::with_capacity(self.live());
        let mut text = Vec::with_capacity(self.text.len());
        for (old, node) in self.nodes.iter().enumerate() {
            if node.is(flags::DELETED) {
                continue;
            }
            let new = id_of(nodes.len());
            remap[old] = new;
            let start = node.text as usize;
            let end = if node.is(flags::ORIGINAL) {
                let original = start + usize::from(node.len) + 1;
                original + memchr::memchr(0, &self.text[original..]).unwrap_or(0) + 1
            } else {
                start + usize::from(node.len) + 1
            };
            let offset = u32::try_from(text.len()).unwrap_or(u32::MAX);
            text.extend_from_slice(&self.text[start..end.min(self.text.len())]);
            nodes.push(Node {
                text: offset,
                ..*node
            });
        }
        let map = |id: u32| if id == NONE { NONE } else { remap[id as usize] };
        for node in &mut nodes {
            node.parent = map(node.parent);
            node.first_child = map(node.first_child);
            node.next_sibling = map(node.next_sibling);
        }
        self.stamps = self
            .stamps
            .iter()
            .filter_map(|(&id, &stamp)| {
                let new = remap[id as usize];
                (new != NONE).then_some((new, stamp))
            })
            .collect();
        self.nodes = nodes;
        self.text = text;
        self.deleted = 0;
    }
}

/// Converts a node position into an ID. Positions always fit: [`Tree::push`] refuses more.
pub(crate) fn id_of(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(NONE)
}

/// The entries of a folder, newest first.
#[derive(Debug)]
pub(crate) struct Children<'a> {
    tree: &'a Tree,
    next: u32,
}

impl Iterator for Children<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        if self.next == NONE {
            return None;
        }
        let current = self.next;
        self.next = self.tree.nodes[current as usize].next_sibling;
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> (Tree, u32, u32, u32) {
        let mut tree = Tree::default();
        let root = tree.add_root(Path::new("/home/u")).expect("root");
        let docs = tree.add(root, b"Documents", true).expect("docs");
        let file = tree.add(docs, b"Report.PDF", false).expect("file");
        tree.add(docs, b"notes.md", false).expect("notes");
        (tree, root, docs, file)
    }

    #[test]
    fn stores_folded_and_original_names() {
        let (tree, root, docs, file) = sample();
        assert_eq!(tree.folded(file), b"report.pdf");
        assert_eq!(tree.name(file), b"Report.PDF");
        assert_eq!(tree.node(file).kind, FileKind::Document.index());
        assert_eq!(tree.folded(docs), b"documents");
        assert_eq!(tree.name(root), b"/home/u");
        assert_eq!(tree.path(file), Path::new("/home/u/Documents/Report.PDF"));
        assert_eq!(tree.depth(file), 1);
        assert_eq!(tree.depth(docs), 0);
        assert_eq!(tree.children(docs).count(), 2);
    }

    #[test]
    fn looks_up_paths() {
        let (tree, root, docs, file) = sample();
        assert_eq!(tree.lookup(Path::new("/home/u")), Some(root));
        assert_eq!(tree.lookup(Path::new("/home/u/Documents")), Some(docs));
        assert_eq!(
            tree.lookup(Path::new("/home/u/Documents/Report.PDF")),
            Some(file)
        );
        assert_eq!(tree.lookup(Path::new("/home/u/Documents/report.pdf")), None);
        assert_eq!(tree.lookup(Path::new("/elsewhere")), None);
    }

    #[test]
    fn removes_subtrees_and_compacts() {
        let (mut tree, root, docs, _) = sample();
        let music = tree.add(root, b"Music", true).expect("music");
        tree.add(music, b"song.mp3", false).expect("song");
        tree.stamps.insert(docs, 7);
        tree.stamps.insert(music, 9);
        tree.remove(docs);
        assert_eq!(tree.deleted, 3);
        assert_eq!(tree.children(root).collect::<Vec<_>>(), [music]);
        assert_eq!(tree.lookup(Path::new("/home/u/Documents")), None);
        assert!(!tree.stamps.contains_key(&docs));

        tree.compact();
        assert_eq!(tree.deleted, 0);
        assert_eq!(tree.nodes.len(), 3);
        let music = tree.lookup(Path::new("/home/u/Music")).expect("music");
        assert_eq!(tree.stamps.get(&music), Some(&9));
        let song = tree
            .lookup(Path::new("/home/u/Music/song.mp3"))
            .expect("song");
        assert_eq!(tree.name(song), b"song.mp3");
        assert_eq!(tree.text, b"/home/u\0music\0Music\0song.mp3\0");
    }

    #[test]
    fn removes_middle_siblings() {
        let (mut tree, root, _, _) = sample();
        let a = tree.add(root, b"a", false).expect("a");
        let b = tree.add(root, b"b", false).expect("b");
        tree.remove(a);
        let names: Vec<&[u8]> = tree.children(root).map(|id| tree.name(id)).collect();
        assert_eq!(names, [b"b".as_slice(), b"Documents"]);
        tree.remove(b);
        assert_eq!(tree.children(root).count(), 1);
    }
}
