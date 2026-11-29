//! **Diffs between two commits of a Verdant-hosted Git history (`vcs_git_tree_diff.rs`, VE-90)**:
//! the changed paths `git diff <from> <to>` reports, with Git's raw status letters, rename
//! similarity and line hunks, read straight from the hosted pack with no Git process
//! (AUTH-GIT-DIFF).
//!
//! The authority is Git 2.43.0's tree diff and its diffcore rename detection, with the defaults
//! `git diff` runs with (`diff.renames` on, 50% similarity, rename limit 1000):
//! - Paths pair by name between the two trees, in Git's path order; a path whose kind of entry
//!   changed (file, symbolic link, gitlink) is a type change `T`.
//! - Deleted paths are rename sources and added paths destinations. A destination first takes
//!   an unused source with the same blob, preferring the same basename (`find_exact_renames`);
//!   then sources and destinations whose basenames are unique pair at 75% similarity
//!   (`find_basename_matches`); then every remaining pair is scored and the best pairs at 50% or
//!   more are taken, keeping each destination's four best sources (`diffcore_rename`).
//! - Similarity is the share of the larger file's bytes copied from the source, counted over
//!   spans that end at a LF or after 64 bytes, hashed into Git's span table (`diffcore-delta.c`).

use serde::{Deserialize, Serialize};

use super::diff::{catalog, diff_lines, is_binary, ranked, GitHunk};
use super::{header_links, parse_tree, refuse, GitObjectKind, VerdantGitHistory};
use crate::error::StitchCustodyError;

const TREE_MODE: &str = "40000";
const GITLINK_MODE: &str = "160000";

/// One changed path between two commits, as `git diff --raw` and its patch report it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPathDiff {
    /// The path in the newer tree (the older one's for a deletion).
    pub path: String,
    /// The path in the older tree; it differs from `path` only for a rename.
    pub old_path: String,
    /// The mode in the older tree, `None` for an addition.
    pub old_mode: Option<String>,
    /// The mode in the newer tree, `None` for a deletion.
    pub new_mode: Option<String>,
    /// The blob (or gitlink commit) id in the older tree.
    pub old_blob: Option<String>,
    /// The blob (or gitlink commit) id in the newer tree.
    pub new_blob: Option<String>,
    /// `A`, `D`, `M`, `R` or `T` (diff-format(5)).
    pub status: String,
    /// A rename's similarity index in percent, as `R<score>` and `similarity index` give it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity: Option<u32>,
    /// Either side is binary; a binary path carries no hunks.
    pub binary: bool,
    /// The line hunks, in the unified format.
    pub hunks: Vec<GitHunk>,
}

type Entry = (String, String);

/// Reads one object of the history by id.
pub type GitObjectReader<'a> =
    dyn FnMut(&str) -> Result<(GitObjectKind, Vec<u8>), StitchCustodyError> + 'a;

fn regular(mode: &str) -> bool {
    mode.starts_with("100")
}

/// The kind of an entry: a regular file, a symbolic link or a gitlink.
fn kind(mode: &str) -> &str {
    if regular(mode) {
        "file"
    } else {
        mode
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `basename_same`.
fn basename_same(a: &str, b: &str) -> bool {
    basename(a) == basename(b)
}

/// A tree's entries in Git's order, each keyed by its name, and `/` after a tree's name.
fn tree_entries(
    read: &mut GitObjectReader<'_>,
    tree: Option<&str>,
) -> Result<Vec<(Vec<u8>, Entry)>, StitchCustodyError> {
    let Some(t) = tree else {
        return Ok(Vec::new());
    };
    let (k, payload) = read(t)?;
    if k != GitObjectKind::Tree {
        return Err(refuse(format!("{t} is not a tree")));
    }
    let out: Vec<(Vec<u8>, Entry)> = parse_tree(&payload)?
        .into_iter()
        .map(|(m, mut n, id)| {
            if m == TREE_MODE {
                n.push(b'/');
            }
            (n, (m, id))
        })
        .collect();
    Ok(out)
}

type Change = (String, Option<Entry>, Option<Entry>);

/// Paths whose entries differ between two trees, in Git's order, skipping subtrees with the same
/// id (`diff_tree`). A directory sorts as its name and `/`, so full paths come out in byte order.
fn changed_entries(
    read: &mut GitObjectReader<'_>,
    a: Option<&str>,
    b: Option<&str>,
    at: &str,
    out: &mut Vec<Change>,
) -> Result<(), StitchCustodyError> {
    let (ea, eb) = (tree_entries(read, a)?, tree_entries(read, b)?);
    let (mut i, mut j) = (0, 0);
    while i < ea.len() || j < eb.len() {
        let order = match (ea.get(i), eb.get(j)) {
            (Some(x), Some(y)) => x.0.cmp(&y.0),
            (Some(_), None) => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Greater,
        };
        let (key, x, y) = match order {
            std::cmp::Ordering::Less => (&ea[i].0, Some(&ea[i].1), None),
            std::cmp::Ordering::Greater => (&eb[j].0, None, Some(&eb[j].1)),
            std::cmp::Ordering::Equal => (&ea[i].0, Some(&ea[i].1), Some(&eb[j].1)),
        };
        if order.is_le() {
            i += 1;
        }
        if order.is_ge() {
            j += 1;
        }
        if x == y {
            continue;
        }
        let name = String::from_utf8_lossy(key.strip_suffix(b"/").unwrap_or(key));
        let full = if at.is_empty() {
            name.into_owned()
        } else {
            format!("{at}/{name}")
        };
        if key.ends_with(b"/") {
            let id = |e: Option<&Entry>| e.map(|(_, id)| id.clone());
            changed_entries(read, id(x).as_deref(), id(y).as_deref(), &full, out)?;
        } else {
            out.push((full, x.cloned(), y.cloned()));
        }
    }
    Ok(())
}

/// `hash_chars`: span lengths by span hash, sorted by hash.
fn spans(data: &[u8]) -> Vec<(u32, u64)> {
    let h = &catalog().spanhash;
    let text = !is_binary(data);
    let mut out = Vec::new();
    let (mut n, mut a1, mut a2) = (0u32, 0u32, 0u32);
    for (i, &c) in data.iter().enumerate() {
        if text && c == b'\r' && data.get(i + 1) == Some(&b'\n') {
            continue;
        }
        let old1 = a1;
        a1 = (a1 << h.accum_shift) ^ (a2 >> h.accum_carry);
        a2 = (a2 << h.accum_shift) ^ (old1 >> h.accum_carry);
        a1 = a1.wrapping_add(u32::from(c));
        n += 1;
        if n < h.chunk_bytes && c != b'\n' {
            continue;
        }
        let hv = a1.wrapping_add(a2.wrapping_mul(h.accum_multiplier)) % h.hash_base;
        out.push((hv, u64::from(n)));
        n = 0;
        a1 = 0;
        a2 = 0;
    }
    let mut out: Vec<(u32, u64)> = ranked(out.len(), &|x, y| out[x].0.cmp(&out[y].0))
        .into_iter()
        .map(|i| out[i])
        .collect();
    out.dedup_by(|later, kept| {
        let same = later.0 == kept.0;
        if same {
            kept.1 += later.1;
        }
        same
    });
    out
}

/// A rename candidate with its content and span counts, computed once.
struct Side {
    path: String,
    entry: Entry,
    data: Vec<u8>,
    spans: Option<Vec<(u32, u64)>>,
}

impl Side {
    fn new(path: &str, entry: &Entry, data: Vec<u8>) -> Self {
        Self {
            path: path.to_string(),
            entry: entry.clone(),
            data,
            spans: None,
        }
    }
    fn spans(&mut self) {
        if self.spans.is_none() {
            self.spans = Some(spans(&self.data));
        }
    }
}

/// `estimate_similarity`: 0 for a non-regular file or a size change too large for `minimum`.
fn similarity(src: &mut Side, dst: &mut Side, minimum: u32) -> u32 {
    if !regular(&src.entry.0) || !regular(&dst.entry.0) {
        return 0;
    }
    let max_score = f64::from(catalog().defaults.max_score);
    let (s, d) = (src.data.len(), dst.data.len());
    let (max, delta) = (s.max(d), s.max(d) - s.min(d));
    if (max as f64) * (max_score - f64::from(minimum)) < (delta as f64) * max_score {
        return 0;
    }
    if d == 0 {
        return 0;
    }
    src.spans();
    dst.spans();
    let (ss, ds) = (
        src.spans.as_deref().unwrap_or_default(),
        dst.spans.as_deref().unwrap_or_default(),
    );
    // diffcore_count_changes: what of each source span the destination still holds.
    let (mut copied, mut j) = (0u64, 0);
    for &(k, sc) in ss {
        while j < ds.len() && ds[j].0 < k {
            j += 1;
        }
        if j < ds.len() && ds[j].0 == k {
            copied += sc.min(ds[j].1);
        }
    }
    (copied as f64 * max_score / max as f64) as u32
}

/// A scored source for a destination (`struct diff_score`); `dst` is `None` for an empty slot.
#[derive(Clone, Copy, Default)]
struct Score {
    src: usize,
    dst: Option<usize>,
    score: u32,
    name_score: bool,
}

/// `score_compare`: the better pair orders first, empty slots last.
fn score_order(a: &Score, b: &Score) -> std::cmp::Ordering {
    use std::cmp::Ordering::{Equal, Greater, Less};
    match (a.dst, b.dst) {
        (None, None) => Equal,
        (None, Some(_)) => Greater,
        (Some(_), None) => Less,
        _ if a.score == b.score => b.name_score.cmp(&a.name_score),
        _ => b.score.cmp(&a.score),
    }
}

/// Basenames and their indices, sorted.
fn sorted(v: Vec<(&str, usize)>) -> Vec<(&str, usize)> {
    ranked(v.len(), &|x, y| v[x].cmp(&v[y]))
        .into_iter()
        .map(|i| v[i])
        .collect()
}

/// Where `base` stands among sorted `names`: `None` when absent, `Some(None)` when more than one
/// path has it.
fn unique(names: &[(&str, usize)], base: &str) -> Option<Option<usize>> {
    let at = names.partition_point(|n| n.0 < base);
    let hit = names.get(at).filter(|n| n.0 == base)?;
    Some(
        names
            .get(at + 1)
            .filter(|n| n.0 == base)
            .map_or(Some(hit.1), |_| None),
    )
}

/// Rename pairs by destination: the source index and score, as `diffcore_rename` finds them.
fn renames(srcs: &mut [Side], dsts: &mut [Side]) -> Vec<Option<(usize, u32)>> {
    let d = &catalog().defaults;
    let mut found: Vec<Option<(usize, u32)>> = vec![None; dsts.len()];
    let mut used = vec![false; srcs.len()];
    // find_exact_renames, weighing at most `identicalAlternatives` sources per destination.
    for (di, dst) in dsts.iter().enumerate() {
        let mut best: Option<(usize, u32)> = None;
        let mut left = d.identical_alternatives;
        for (si, src) in srcs.iter().enumerate() {
            if src.entry.1 != dst.entry.1 || used[si] {
                continue;
            }
            if (!regular(&src.entry.0) || !regular(&dst.entry.0)) && src.entry.0 != dst.entry.0 {
                continue;
            }
            let score = 1 + u32::from(basename_same(&src.path, &dst.path));
            if best.is_none_or(|(_, b)| score > b) {
                best = Some((si, score));
                if score == 1 + 1 {
                    break;
                }
            }
            left -= 1;
            if left == 0 {
                break;
            }
        }
        if let Some((si, _)) = best {
            used[si] = true;
            found[di] = Some((si, d.max_score));
        }
    }
    // find_basename_matches, at the score `basenameFactor` of the way from the rename score to a
    // full match, for basenames unique among the remaining sources and destinations.
    let basename_min =
        d.rename_score + (d.basename_factor * f64::from(d.max_score - d.rename_score)) as u32;
    let src_live: Vec<usize> = (0..srcs.len()).filter(|&s| !used[s]).collect();
    let pairs: Vec<(usize, usize)> = {
        let sources = sorted(
            src_live
                .iter()
                .map(|&s| (basename(&srcs[s].path), s))
                .collect(),
        );
        let dests = sorted(
            (0..dsts.len())
                .filter(|&i| found[i].is_none())
                .map(|i| (basename(&dsts[i].path), i))
                .collect(),
        );
        src_live
            .iter()
            .filter_map(|&si| {
                let base = basename(&srcs[si].path);
                match (unique(&sources, base), unique(&dests, base)) {
                    (Some(Some(s)), Some(Some(di))) if s == si => Some((si, di)),
                    _ => None,
                }
            })
            .collect()
    };
    for (si, di) in pairs {
        let score = similarity(&mut srcs[si], &mut dsts[di], basename_min);
        if found[di].is_none() && score >= basename_min {
            used[si] = true;
            found[di] = Some((si, score));
        }
    }
    // The inexact matrix, unless it exceeds the rename limit squared.
    let src_live: Vec<usize> = (0..srcs.len()).filter(|&s| !used[s]).collect();
    let dst_live: Vec<usize> = (0..dsts.len()).filter(|&i| found[i].is_none()).collect();
    if src_live.is_empty()
        || dst_live.is_empty()
        || dst_live.len() * src_live.len() > d.rename_limit * d.rename_limit
    {
        return found;
    }
    let mut mx: Vec<Score> = Vec::with_capacity(dst_live.len() * d.candidates_per_destination);
    for &di in &dst_live {
        let mut m = vec![Score::default(); d.candidates_per_destination];
        for &si in &src_live {
            let o = Score {
                src: si,
                dst: Some(di),
                score: similarity(&mut srcs[si], &mut dsts[di], d.rename_score),
                name_score: basename_same(&srcs[si].path, &dsts[di].path),
            };
            // record_if_better: replace the worst slot when it orders after this pair.
            let mut worst = 0;
            for i in 1..m.len() {
                if score_order(&m[i], &m[worst]).is_gt() {
                    worst = i;
                }
            }
            if score_order(&m[worst], &o).is_gt() {
                m[worst] = o;
            }
        }
        mx.extend(m);
    }
    // STABLE_QSORT: equal pairs keep their order.
    for m in ranked(mx.len(), &|x, y| score_order(&mx[x], &mx[y]))
        .into_iter()
        .map(|i| mx[i])
    {
        let Some(di) = m.dst else { break };
        if m.score < d.rename_score {
            break;
        }
        if found[di].is_some() || used[m.src] {
            continue;
        }
        used[m.src] = true;
        found[di] = Some((m.src, m.score));
    }
    found
}

fn content(read: &mut GitObjectReader<'_>, e: &Entry) -> Result<Vec<u8>, StitchCustodyError> {
    if e.0 == GITLINK_MODE {
        return Ok(format!("Subproject commit {}\n", e.1).into_bytes());
    }
    Ok(read(&e.1)?.1)
}

fn root_of(read: &mut GitObjectReader<'_>, commit: &str) -> Result<String, StitchCustodyError> {
    let (k, c) = read(commit)?;
    if k != GitObjectKind::Commit {
        return Err(refuse(format!("{commit} is not a commit")));
    }
    header_links(k, &c)
        .into_iter()
        .next()
        .ok_or_else(|| refuse(format!("commit {commit} names no tree")))
}

/// The changes from commit `from` to commit `to` as `git diff <from> <to>` reports them, in its
/// order, reading objects through `read`.
pub fn diff_commits(
    read: &mut GitObjectReader<'_>,
    from: &str,
    to: &str,
) -> Result<Vec<GitPathDiff>, StitchCustodyError> {
    let (ra, rb) = (root_of(read, from)?, root_of(read, to)?);
    let mut changed = Vec::new();
    changed_entries(read, Some(&ra), Some(&rb), "", &mut changed)?;
    // Each changed path's place among the rename sources (deletions) or destinations (additions).
    let (mut srcs, mut dsts, mut slot) =
        (Vec::new(), Vec::new(), Vec::with_capacity(changed.len()));
    for (p, x, y) in &changed {
        slot.push(match (x, y) {
            (Some(e), None) => {
                srcs.push(Side::new(p, e, content(read, e)?));
                Some(srcs.len() - 1)
            }
            (None, Some(e)) => {
                dsts.push(Side::new(p, e, content(read, e)?));
                Some(dsts.len() - 1)
            }
            _ => None,
        });
    }
    let found = renames(&mut srcs, &mut dsts);
    let mut gone = vec![false; srcs.len()];
    for &(si, _) in found.iter().flatten() {
        gone[si] = true;
    }
    let (max_score, percent) = (catalog().defaults.max_score, catalog().defaults.percent);
    let mut out = Vec::new();
    for ((p, x, y), at) in changed.iter().zip(slot) {
        let (old_bytes, new_bytes, rename) = match (x, y, at) {
            (Some(_), None, Some(si)) if gone[si] => continue,
            (Some(_), None, Some(si)) => (srcs[si].data.clone(), Vec::new(), None),
            (None, Some(_), Some(di)) => match found[di] {
                Some((si, score)) => (
                    srcs[si].data.clone(),
                    dsts[di].data.clone(),
                    Some((si, score)),
                ),
                None => (Vec::new(), dsts[di].data.clone(), None),
            },
            (Some(a), Some(b), _) => (content(read, a)?, content(read, b)?, None),
            _ => (Vec::new(), Vec::new(), None),
        };
        let (old_path, old, similarity) = match rename {
            Some((si, score)) => (
                srcs[si].path.clone(),
                Some(srcs[si].entry.clone()),
                Some((f64::from(score) * f64::from(percent) / f64::from(max_score)) as u32),
            ),
            None => (p.clone(), x.clone(), None),
        };
        let status = match (&old, y) {
            _ if rename.is_some() => "R",
            (None, _) => "A",
            (_, None) => "D",
            (Some(o), Some(n)) if kind(&o.0) != kind(&n.0) => "T",
            _ => "M",
        };
        let binary =
            (old.is_some() && is_binary(&old_bytes)) || (y.is_some() && is_binary(&new_bytes));
        let same_blob = old.as_ref().map(|e| &e.1) == y.as_ref().map(|e| &e.1);
        let hunks = if binary {
            Vec::new()
        } else if status == "T" {
            // A type change is patched as a deletion and an addition (`diff.c`).
            let mut h = diff_lines(&old_bytes, &[]);
            h.extend(diff_lines(&[], &new_bytes));
            h
        } else if same_blob {
            Vec::new()
        } else {
            diff_lines(&old_bytes, &new_bytes)
        };
        out.push(GitPathDiff {
            path: p.clone(),
            old_path,
            old_mode: old.as_ref().map(|e| e.0.clone()),
            new_mode: y.as_ref().map(|e| e.0.clone()),
            old_blob: old.as_ref().map(|e| e.1.clone()),
            new_blob: y.as_ref().map(|e| e.1.clone()),
            status: status.to_string(),
            similarity,
            binary,
            hunks,
        });
    }
    Ok(out)
}

impl VerdantGitHistory {
    /// The changes from commit `from` to commit `to` of this history, as `git diff <from> <to>`
    /// reports them, after re-hashing every object of the pack.
    pub fn diff(&self, from: &str, to: &str) -> Result<Vec<GitPathDiff>, StitchCustodyError> {
        let (entries, _) = self.verified()?;
        diff_commits(&mut |id| self.object_from(&entries, id), from, to)
    }
}
