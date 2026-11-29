//! **Writing to a Verdant-hosted Git history (`vcs_git_write.rs`, VE-87)**: a change is committed
//! inside Verdant, on the hosted history itself, so no outside Git service writes Verdant's code.
//!
//! The Git formats stay the authority (gitformat-loose(5), gitformat-pack(5)):
//! - A changed file becomes a blob, and every tree on its path is rewritten. A tree lists its entries
//!   sorted by name, a directory compared as its name followed by `/`, and an emptied directory is
//!   dropped, because Git records no empty trees in a commit.
//! - The commit names the new tree, the branch's current commit as its one parent, an author and a
//!   committer line (`<name> <<address>> <seconds> +0000`), then a blank line and the message.
//! - The new objects are appended to the pack as whole entries after every existing one, so each
//!   delta still finds its base at the same offset, and the object count and SHA-1 trailer are
//!   rewritten. Only the branch moves, and only forward.

use std::collections::BTreeMap;
use std::io::Write;

use super::{
    git_object_id, header_links, id_len, parse_tree, refuse, safe_entry_name, unhex, GitObjectKind,
    VerdantGitHistory, FOUR, MORE, SEVEN, SEVEN_BITS, TWO,
};
use crate::error::StitchCustodyError;

/// One change to a file: its `/`-separated path in the tree, and its new bytes, or `None` to remove it.
pub type GitFileChange = (String, Option<Vec<u8>>);

const FILE_MODE: &str = "100644";
const TREE_MODE: &str = "40000";

/// A tree being rebuilt: subtrees by name, and every other entry as `(mode, id)`.
#[derive(Default)]
struct Node {
    dirs: BTreeMap<Vec<u8>, Node>,
    leaves: BTreeMap<Vec<u8>, (String, String)>,
}

/// The pack type code Git writes for a whole object (gitformat-pack(5)).
fn type_code(kind: GitObjectKind) -> u8 {
    let one = 1u8;
    match kind {
        GitObjectKind::Commit => one,
        GitObjectKind::Tree => one + one,
        GitObjectKind::Blob => one + one + one,
        GitObjectKind::Tag => one << TWO,
    }
}

/// A whole pack entry: the type and size header, then the zlib-deflated payload.
fn pack_entry(kind: GitObjectKind, payload: &[u8]) -> Result<Vec<u8>, StitchCustodyError> {
    let low = (1usize << FOUR) - 1;
    let mut size = payload.len();
    let mut first = (type_code(kind) << FOUR) | u8::try_from(size & low).unwrap_or(0);
    size >>= FOUR;
    let mut out = Vec::new();
    while size > 0 {
        out.push(first | MORE);
        first = u8::try_from(size & usize::from(SEVEN_BITS)).unwrap_or(0);
        size >>= SEVEN;
    }
    out.push(first);
    let mut z = flate2::write::ZlibEncoder::new(out, flate2::Compression::default());
    z.write_all(payload)
        .map_err(|e| refuse(format!("deflate a new object: {e}")))?;
    z.finish()
        .map_err(|e| refuse(format!("deflate a new object: {e}")))
}

/// Git orders tree entries by name, comparing a directory as its name followed by `/`.
fn tree_payload(entries: &mut [(String, Vec<u8>, String)]) -> Result<Vec<u8>, StitchCustodyError> {
    let key = |(mode, name, _): &(String, Vec<u8>, String)| {
        let mut k = name.clone();
        if mode == TREE_MODE {
            k.push(b'/');
        }
        k
    };
    entries.sort_by_key(key);
    let mut out = Vec::new();
    for (mode, name, id) in entries.iter() {
        out.extend_from_slice(mode.as_bytes());
        out.push(b' ');
        out.extend_from_slice(name);
        out.push(0);
        out.extend_from_slice(&unhex(id)?);
    }
    Ok(out)
}

impl VerdantGitHistory {
    fn load_node(
        &self,
        entries: &BTreeMap<String, super::PackEntry>,
        tree: &str,
    ) -> Result<Node, StitchCustodyError> {
        let (_, t) = self.object_from(entries, tree)?;
        let mut node = Node::default();
        for (mode, name, id) in parse_tree(&t)? {
            if mode == TREE_MODE {
                node.dirs.insert(name, self.load_node(entries, &id)?);
            } else {
                node.leaves.insert(name, (mode, id));
            }
        }
        Ok(node)
    }

    /// Writes `node` and its subtrees as tree objects, returning its id, or `None` when it is empty.
    fn store_node(
        node: Node,
        new: &mut BTreeMap<String, (GitObjectKind, Vec<u8>)>,
    ) -> Result<Option<String>, StitchCustodyError> {
        let mut list: Vec<(String, Vec<u8>, String)> = Vec::new();
        for (name, sub) in node.dirs {
            if let Some(id) = Self::store_node(sub, new)? {
                list.push((TREE_MODE.to_string(), name, id));
            }
        }
        for (name, (mode, id)) in node.leaves {
            list.push((mode, name, id));
        }
        if list.is_empty() {
            return Ok(None);
        }
        let payload = tree_payload(&mut list)?;
        let id = git_object_id(GitObjectKind::Tree, &payload);
        new.insert(id.clone(), (GitObjectKind::Tree, payload));
        Ok(Some(id))
    }

    /// Commits `changes` on `branch` as one new commit whose parent is the branch's current commit,
    /// and returns the history with the branch moved to it, plus the new commit's id. `identity`
    /// is `<name> <<address>>` and names both author and committer; `seconds` is the commit time.
    /// Refuses an unknown branch, an unsafe or conflicting path, a removal of a missing file, a
    /// change that leaves the tree as it was, and an empty tree.
    pub fn commit_changes(
        &self,
        branch: &str,
        changes: &[GitFileChange],
        message: &str,
        identity: &str,
        seconds: u64,
    ) -> Result<(Self, String), StitchCustodyError> {
        let (entries, _) = self.verified()?;
        let parent = self
            .refs
            .get(branch)
            .filter(|_| branch.starts_with("refs/heads/"))
            .ok_or_else(|| refuse(format!("`{branch}` is not a branch of this history")))?
            .clone();
        let identity = identity.trim();
        if identity.contains(['\n', '\0']) || !identity.ends_with('>') || !identity.contains(" <") {
            return Err(refuse(format!(
                "`{identity}` is not a Git identity `<name> <<address>>`"
            )));
        }
        let (_, commit) = self.object_from(&entries, &parent)?;
        let old_tree = header_links(GitObjectKind::Commit, &commit)
            .into_iter()
            .next()
            .ok_or_else(|| refuse(format!("commit {parent} names no tree")))?;
        let mut root = self.load_node(&entries, &old_tree)?;
        let mut new: BTreeMap<String, (GitObjectKind, Vec<u8>)> = BTreeMap::new();
        for (path, bytes) in changes {
            let parts: Vec<&str> = path.split('/').collect();
            if parts.iter().any(|p| !safe_entry_name(p)) {
                return Err(refuse(format!("`{path}` is not a safe tree path")));
            }
            let (file, dirs) = parts
                .split_last()
                .ok_or_else(|| refuse("empty path".into()))?;
            let mut node = &mut root;
            for d in dirs {
                let d = d.as_bytes().to_vec();
                if node.leaves.contains_key(&d) {
                    return Err(refuse(format!("`{path}` runs through a file")));
                }
                node = node.dirs.entry(d).or_default();
            }
            let name = file.as_bytes().to_vec();
            if node.dirs.contains_key(&name) {
                return Err(refuse(format!("`{path}` is a directory")));
            }
            match bytes {
                Some(b) => {
                    let id = git_object_id(GitObjectKind::Blob, b);
                    let mode = node
                        .leaves
                        .get(&name)
                        .map_or(FILE_MODE.to_string(), |(m, _)| m.clone());
                    node.leaves.insert(name, (mode, id.clone()));
                    new.insert(id, (GitObjectKind::Blob, b.clone()));
                }
                None => {
                    if node.leaves.remove(&name).is_none() {
                        return Err(refuse(format!("`{path}` is not a file of {parent}")));
                    }
                }
            }
        }
        let tree = Self::store_node(root, &mut new)?
            .ok_or_else(|| refuse("the change leaves an empty tree".to_string()))?;
        if tree == old_tree {
            return Err(refuse(format!(
                "the change leaves {parent}'s tree as it was"
            )));
        }
        let stamp = format!("{identity} {seconds} +0000");
        let payload = format!(
            "tree {tree}\nparent {parent}\nauthor {stamp}\ncommitter {stamp}\n\n{}\n",
            message.trim_end()
        )
        .into_bytes();
        let id = git_object_id(GitObjectKind::Commit, &payload);
        new.insert(id.clone(), (GitObjectKind::Commit, payload));
        new.retain(|oid, _| !entries.contains_key(oid));

        let trailer = self.pack.len() - id_len();
        let mut pack = self.pack[..trailer].to_vec();
        let count = u32::try_from(entries.len() + new.len())
            .map_err(|_| refuse("pack would hold more objects than it can count".to_string()))?;
        pack[FOUR + FOUR..FOUR * (TWO + 1)].copy_from_slice(&count.to_be_bytes());
        for (kind, payload) in new.values() {
            pack.extend_from_slice(&pack_entry(*kind, payload)?);
        }
        let sum = <sha1::Sha1 as sha1::Digest>::digest(&pack);
        pack.extend_from_slice(&sum);
        let mut refs = self.refs.clone();
        refs.insert(branch.to_string(), id.clone());
        let next = Self {
            pack,
            refs,
            head: self.head.clone(),
        };
        next.verify()?;
        Ok((next, id))
    }
}
