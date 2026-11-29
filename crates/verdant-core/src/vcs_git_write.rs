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
    git_object_id, header_links, hex, id_len, parse_tree, refuse, safe_entry_name, unhex,
    GitObjectKind, VerdantGitHistory, EIGHT, FOUR, MORE, SEVEN, SEVEN_BITS, TWO,
};
use crate::error::StitchCustodyError;

/// One change to a file: its `/`-separated path in the tree, and its new bytes, or `None` to remove it.
pub type GitFileChange = (String, Option<Vec<u8>>);

const FILE_MODE: &str = "100644";
const TREE_MODE: &str = "40000";
const GITLINK_MODE: &str = "160000";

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

    /// Builds the commit of `changes` on `branch`, whose one parent is the branch's current commit,
    /// and returns its pack tail: the new objects as whole pack entries, to append after every
    /// existing entry. `identity` is `<name> <<address>>` and names both author and committer;
    /// `seconds` is the commit time. Refuses an unknown branch, an unsafe or conflicting path, a
    /// removal of a missing file, a change that leaves the tree as it was, and an empty tree.
    pub fn commit_tail(
        &self,
        branch: &str,
        changes: &[GitFileChange],
        message: &str,
        identity: &str,
        seconds: u64,
    ) -> Result<CommitTail, StitchCustodyError> {
        let (entries, _) = self.verified()?;
        self.tail_with(&entries, branch, None, changes, message, identity, seconds)
    }

    /// The commit a new commit on `branch` follows. With no `from`, `branch` must be a branch of
    /// this history. With `from`, `branch` is created at the head of the branch `from` names, as
    /// `git branch <branch> <from>` does: it must be a well-formed branch name the history does
    /// not have yet (git-check-ref-format(1), `refFormat` in `AUTH-GIT-OBJECT-FORMAT`).
    fn parent_of(&self, branch: &str, from: Option<&str>) -> Result<String, StitchCustodyError> {
        let head_of = |name: &str| {
            self.refs
                .get(name)
                .filter(|_| name.starts_with(BRANCH_PREFIX))
                .cloned()
                .ok_or_else(|| refuse(format!("`{name}` is not a branch of this history")))
        };
        match from {
            None => head_of(branch),
            Some(from) => {
                if self.refs.contains_key(branch) {
                    return Err(refuse(format!(
                        "`{branch}` already exists; a write names `from` only to create a branch"
                    )));
                }
                check_branch_name(branch)?;
                head_of(from)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn tail_with(
        &self,
        entries: &BTreeMap<String, super::PackEntry>,
        branch: &str,
        from: Option<&str>,
        changes: &[GitFileChange],
        message: &str,
        identity: &str,
        seconds: u64,
    ) -> Result<CommitTail, StitchCustodyError> {
        let parent = self.parent_of(branch, from)?;
        let identity = identity.trim();
        if identity.contains(['\n', '\0']) || !identity.ends_with('>') || !identity.contains(" <") {
            return Err(refuse(format!(
                "`{identity}` is not a Git identity `<name> <<address>>`"
            )));
        }
        let (_, commit) = self.object_from(entries, &parent)?;
        let old_tree = header_links(GitObjectKind::Commit, &commit)
            .into_iter()
            .next()
            .ok_or_else(|| refuse(format!("commit {parent} names no tree")))?;
        let mut root = self.load_node(entries, &old_tree)?;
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
        // Closure: every id a new tree names is a new object or already in the pack.
        for (kind, payload) in new.values() {
            if *kind == GitObjectKind::Tree {
                for (mode, _, eid) in parse_tree(payload)? {
                    if mode != GITLINK_MODE
                        && !new.contains_key(&eid)
                        && !entries.contains_key(&eid)
                    {
                        return Err(refuse(format!(
                            "new tree names {eid}, which is not in the history"
                        )));
                    }
                }
            }
        }
        let objects = u32::try_from(entries.len() + new.len())
            .map_err(|_| refuse("pack would hold more objects than it can count".to_string()))?;
        let mut tail = Vec::new();
        let mut ends = Vec::with_capacity(new.len());
        for (kind, payload) in new.values() {
            tail.extend_from_slice(&pack_entry(*kind, payload)?);
            ends.push(tail.len());
        }
        let gitlinks = new
            .values()
            .filter(|(kind, _)| *kind == GitObjectKind::Tree)
            .map(|(_, payload)| {
                parse_tree(payload).map(|t| t.iter().filter(|(m, _, _)| m == GITLINK_MODE).count())
            })
            .sum::<Result<usize, StitchCustodyError>>()?;
        let mut refs = self.refs.clone();
        refs.insert(branch.to_string(), id.clone());
        let added = new
            .into_iter()
            .zip(ends)
            .map(|((oid, (kind, _)), end)| (oid, kind, end))
            .collect();
        Ok(CommitTail {
            commit: id,
            objects,
            tail,
            refs,
            added,
            gitlinks,
        })
    }

    /// Commits `changes` on `branch` (see [`Self::commit_tail`]) and returns the whole history
    /// with the branch moved to the new commit, checked again end to end, plus the commit's id.
    pub fn commit_changes(
        &self,
        branch: &str,
        changes: &[GitFileChange],
        message: &str,
        identity: &str,
        seconds: u64,
    ) -> Result<(Self, String), StitchCustodyError> {
        self.commit_changes_from(branch, None, changes, message, identity, seconds)
    }

    /// [`Self::commit_changes`] on a new `branch` when `from` is given: the commit's parent is the
    /// head of the branch `from` names, and `branch` is added at the new commit, every other ref
    /// unchanged.
    pub fn commit_changes_from(
        &self,
        branch: &str,
        from: Option<&str>,
        changes: &[GitFileChange],
        message: &str,
        identity: &str,
        seconds: u64,
    ) -> Result<(Self, String), StitchCustodyError> {
        let (entries, _) = self.verified()?;
        let t = self.tail_with(&entries, branch, from, changes, message, identity, seconds)?;
        let next = Self {
            pack: append_to_pack(&self.pack, t.objects, &t.tail)?,
            refs: t.refs,
            head: self.head.clone(),
        };
        next.verify()?;
        Ok((next, t.commit))
    }
}

/// A commit built on a history: its id, the pack's new object count, the new pack entries, and
/// the refs with the branch moved to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitTail {
    /// The new commit's id.
    pub commit: String,
    /// The object count the pack header carries after the append.
    pub objects: u32,
    /// The new objects as whole pack entries.
    pub tail: Vec<u8>,
    /// Every ref, with the branch at the new commit.
    pub refs: BTreeMap<String, String>,
    /// Each new object's id and kind, with where its entry ends in `tail`.
    pub added: Vec<(String, GitObjectKind, usize)>,
    /// Gitlink entries the new trees list.
    pub gitlinks: usize,
}

/// `refs/heads/`: where branches live (gitrepository-layout(5)).
const BRANCH_PREFIX: &str = "refs/heads/";

/// Refuses a branch name git-check-ref-format(1) refuses, by the `refFormat` rules of the locked
/// `AUTH-GIT-OBJECT-FORMAT` catalog.
pub fn check_branch_name(name: &str) -> Result<(), StitchCustodyError> {
    let catalog: serde_json::Value = serde_json::from_str(super::LOCKED_GIT_OBJECT_FORMAT_JSON)
        .map_err(|e| refuse(format!("read the Git ref format: {e}")))?;
    let rules = &catalog["refFormat"];
    let text = |k: &str| rules[k].as_str().unwrap_or_default();
    let list = |k: &str| -> Vec<&str> {
        rules[k]
            .as_array()
            .map(|a| a.iter().filter_map(serde_json::Value::as_str).collect())
            .unwrap_or_default()
    };
    let bad = |why: &str| {
        Err(refuse(format!(
            "`{name}` is not a branch name: {why} (git-check-ref-format(1))"
        )))
    };
    let Some(short) = name.strip_prefix(text("branchPrefix")) else {
        return bad("it is not under refs/heads/");
    };
    if short.is_empty() {
        return bad("it names no branch");
    }
    if name.bytes().any(|b| b.is_ascii_control()) {
        return bad("it holds a control byte");
    }
    if let Some(c) = name.chars().find(|c| text("forbiddenBytes").contains(*c)) {
        return bad(&format!("it holds `{c}`"));
    }
    if let Some(q) = list("forbiddenSequences")
        .into_iter()
        .find(|q| name.contains(q))
    {
        return bad(&format!("it holds `{q}`"));
    }
    if list("mayNotBe").contains(&name) {
        return bad("it is a reserved name");
    }
    if let Some(e) = list("mayNotEndWith")
        .into_iter()
        .find(|e| name.ends_with(e))
    {
        return bad(&format!("it ends with `{e}`"));
    }
    let (start, end) = (
        text("componentMayNotStartWith"),
        text("componentMayNotEndWith"),
    );
    if short
        .split('/')
        .any(|c| c.is_empty() || c.starts_with(start) || c.ends_with(end))
    {
        return bad(&format!(
            "a component is empty, starts with `{start}` or ends with `{end}`"
        ));
    }
    Ok(())
}

/// The pack with `tail` appended after every existing entry, its count set to `objects`, and its
/// SHA-1 trailer rewritten.
pub fn append_to_pack(
    pack: &[u8],
    objects: u32,
    tail: &[u8],
) -> Result<Vec<u8>, StitchCustodyError> {
    let trailer = pack
        .len()
        .checked_sub(id_len())
        .filter(|&t| t >= FOUR * (TWO + 1))
        .ok_or_else(|| refuse("pack is truncated".to_string()))?;
    let mut out = Vec::with_capacity(trailer + tail.len() + id_len());
    out.extend_from_slice(&pack[..trailer]);
    out[FOUR + FOUR..FOUR * (TWO + 1)].copy_from_slice(&objects.to_be_bytes());
    out.extend_from_slice(tail);
    let sum = <sha1::Sha1 as sha1::Digest>::digest(&out);
    out.extend_from_slice(&sum);
    Ok(out)
}

/// A history opened once for many reads and writes: its pack index is built and every object
/// re-hashed when it opens, then kept, so reading files and committing cost only what they touch.
/// A commit appends to the pack in place.
pub struct OpenHistory {
    history: VerdantGitHistory,
    entries: BTreeMap<String, super::PackEntry>,
    closure: super::GitClosureReport,
}

impl OpenHistory {
    /// Opens `history`, checking every object and every ref's closure.
    pub fn open(history: VerdantGitHistory) -> Result<Self, StitchCustodyError> {
        let (entries, closure) = history.verified()?;
        Ok(Self {
            history,
            entries,
            closure,
        })
    }

    /// The history as it now stands.
    #[must_use]
    pub fn history(&self) -> &VerdantGitHistory {
        &self.history
    }

    /// The closure as it now stands.
    #[must_use]
    pub fn closure(&self) -> &super::GitClosureReport {
        &self.closure
    }

    /// The changes from commit `from` to commit `to`, as `git diff <from> <to>` reports them
    /// (VE-90, AUTH-GIT-DIFF).
    pub fn diff(
        &self,
        from: &str,
        to: &str,
    ) -> Result<Vec<super::GitPathDiff>, StitchCustodyError> {
        super::diff_commits(
            &mut |id| self.history.object_from(&self.entries, id),
            from,
            to,
        )
    }

    fn root_of(&self, commit: &str) -> Result<String, StitchCustodyError> {
        let (kind, c) = self.history.object_from(&self.entries, commit)?;
        if kind != GitObjectKind::Commit {
            return Err(refuse(format!("{commit} is not a commit")));
        }
        header_links(kind, &c)
            .into_iter()
            .next()
            .ok_or_else(|| refuse(format!("commit {commit} names no tree")))
    }

    /// The mode and bytes of `path` at `commit`, or `None` when it names no file there.
    pub fn read(
        &self,
        commit: &str,
        path: &str,
    ) -> Result<Option<(String, Vec<u8>)>, StitchCustodyError> {
        let mut tree = self.root_of(commit)?;
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            let (_, t) = self.history.object_from(&self.entries, &tree)?;
            let Some((mode, _, id)) = parse_tree(&t)?
                .into_iter()
                .find(|(_, n, _)| n == part.as_bytes())
            else {
                return Ok(None);
            };
            if i + 1 == parts.len() {
                if mode == TREE_MODE || mode == GITLINK_MODE {
                    return Ok(None);
                }
                return Ok(Some((
                    mode,
                    self.history.object_from(&self.entries, &id)?.1,
                )));
            }
            if mode != TREE_MODE {
                return Ok(None);
            }
            tree = id;
        }
        Ok(None)
    }

    /// Every file path at `commit` under `prefix` (all files for an empty prefix), sorted.
    pub fn list(&self, commit: &str, prefix: &str) -> Result<Vec<String>, StitchCustodyError> {
        let prefix = prefix.trim_matches('/');
        let mut out = Vec::new();
        let mut stack = vec![(self.root_of(commit)?, String::new())];
        while let Some((tid, at)) = stack.pop() {
            let (_, t) = self.history.object_from(&self.entries, &tid)?;
            for (mode, name, id) in parse_tree(&t)? {
                let name = String::from_utf8_lossy(&name).into_owned();
                let full = if at.is_empty() {
                    name
                } else {
                    format!("{at}/{name}")
                };
                let inside =
                    prefix.is_empty() || full == prefix || full.starts_with(&format!("{prefix}/"));
                if mode == TREE_MODE {
                    if inside || prefix.starts_with(&format!("{full}/")) {
                        stack.push((id, full));
                    }
                } else if inside && mode != GITLINK_MODE {
                    out.push(full);
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Commits `changes` on `branch` (see [`VerdantGitHistory::commit_tail`]), appending the new
    /// objects to the pack in place, and returns the new commit's id.
    pub fn commit(
        &mut self,
        branch: &str,
        changes: &[GitFileChange],
        message: &str,
        identity: &str,
        seconds: u64,
    ) -> Result<String, StitchCustodyError> {
        self.commit_from(branch, None, changes, message, identity, seconds)
    }

    /// [`Self::commit`], creating `branch` at the head of `from` when `from` is given (see
    /// [`VerdantGitHistory::commit_changes_from`]).
    pub fn commit_from(
        &mut self,
        branch: &str,
        from: Option<&str>,
        changes: &[GitFileChange],
        message: &str,
        identity: &str,
        seconds: u64,
    ) -> Result<String, StitchCustodyError> {
        let t = self.history.tail_with(
            &self.entries,
            branch,
            from,
            changes,
            message,
            identity,
            seconds,
        )?;
        let pack = &mut self.history.pack;
        // Grow the pack by exactly the new objects: a doubling growth of a large history would
        // need twice its size at once, past what a 32-bit WebAssembly memory can hold (`VE-94`).
        pack.try_reserve_exact(t.tail.len()).map_err(|e| {
            refuse(format!(
                "no room to append {} bytes to a {}-byte pack: {e}",
                t.tail.len(),
                pack.len()
            ))
        })?;
        let base = pack.len() - id_len();
        pack.truncate(base);
        pack[FOUR + FOUR..FOUR * (TWO + 1)].copy_from_slice(&t.objects.to_be_bytes());
        pack.extend_from_slice(&t.tail);
        let sum = <sha1::Sha1 as sha1::Digest>::digest(&pack[..]);
        pack.extend_from_slice(&sum);
        let mut start = base;
        for (id, kind, end) in t.added {
            self.entries.insert(
                id,
                super::PackEntry {
                    offset: start,
                    end: base + end,
                    kind,
                },
            );
            start = base + end;
        }
        self.history.refs = t.refs;
        self.closure.objects = self.entries.len();
        self.closure.commits += 1;
        self.closure.gitlinks += t.gitlinks;
        self.closure.refs = self.history.refs.len();
        Ok(t.commit)
    }

    /// The capsule's byte length.
    pub fn capsule_len(&self) -> Result<usize, StitchCustodyError> {
        Ok(self.capsule_prefix()?.len() + self.history.pack.len())
    }

    /// SHA-256 hex of the capsule, hashed from its prefix and the pack without joining them.
    pub fn capsule_kappa(&self) -> Result<String, StitchCustodyError> {
        use sha2::Digest as _;
        let mut h = sha2::Sha256::new();
        h.update(self.capsule_prefix()?);
        h.update(&self.history.pack);
        Ok(hex(&h.finalize()))
    }

    /// Copies capsule bytes `[start, start + out.len())` into `out`, zero past the capsule's end.
    fn capsule_range(&self, prefix: &[u8], start: usize, out: &mut [u8]) {
        out.fill(0);
        let mut filled = 0usize;
        if start < prefix.len() {
            let n = (prefix.len() - start).min(out.len());
            out[..n].copy_from_slice(&prefix[start..start + n]);
            filled = n;
        }
        let pack = &self.history.pack;
        let from = (start + filled).saturating_sub(prefix.len());
        if from < pack.len() {
            let n = (pack.len() - from).min(out.len() - filled);
            out[filled..filled + n].copy_from_slice(&pack[from..from + n]);
        }
    }

    /// Shard `index` of the capsule's systematic `k`-of-`n` Reed-Solomon code, built alone: a data
    /// shard is its slice of the capsule, and a parity shard is encoded stripe by stripe from the
    /// data slices, so the capsule is never joined or held twice.
    pub fn shard(
        &self,
        k: u8,
        n: u8,
        index: u8,
    ) -> Result<crate::network::StitchRsShard, StitchCustodyError> {
        use sha2::Digest as _;
        if k == 0 || n < k || index >= n {
            return Err(refuse(format!("no shard {index} in a {k}-of-{n} code")));
        }
        let prefix = self.capsule_prefix()?;
        let len = prefix.len() + self.history.pack.len();
        let shard_len = len.div_ceil(usize::from(k));
        let mut payload = vec![0u8; shard_len];
        if index < k {
            self.capsule_range(&prefix, usize::from(index) * shard_len, &mut payload);
        } else {
            let stripe = (1usize << (FOUR * (TWO + 1) + EIGHT)).min(shard_len);
            let mut rows = vec![vec![0u8; stripe]; usize::from(k)];
            let mut at = 0usize;
            while at < shard_len {
                let w = stripe.min(shard_len - at);
                for (c, row) in rows.iter_mut().enumerate() {
                    self.capsule_range(&prefix, c * shard_len + at, &mut row[..w]);
                }
                let data: Vec<&[u8]> = rows.iter().map(|r| &r[..w]).collect();
                let mut out = [&mut payload[at..at + w]];
                crate::network::ReedSolomonStitchCodec::encode_parity_rows(
                    &data,
                    k,
                    index - k,
                    &mut out,
                );
                at += w;
            }
        }
        let digest =
            |b: &[u8]| -> [u8; crate::network::SHA256_BYTES] { sha2::Sha256::digest(b).into() };
        let mut manifest = sha2::Sha256::new();
        manifest.update(&prefix);
        manifest.update(&self.history.pack);
        Ok(crate::network::StitchRsShard {
            manifest_root: manifest.finalize().into(),
            original_byte_len: len,
            data_shards_k: k,
            total_shards_n: n,
            index,
            payload_root: digest(&payload),
            payload,
        })
    }

    /// The capsule's header and metadata, which come before the pack.
    pub fn capsule_prefix(&self) -> Result<Vec<u8>, StitchCustodyError> {
        let mut c = VerdantGitHistory {
            pack: Vec::new(),
            refs: self.history.refs.clone(),
            head: self.history.head.clone(),
        }
        .encode_capsule()?;
        c.shrink_to_fit();
        Ok(c)
    }
}
