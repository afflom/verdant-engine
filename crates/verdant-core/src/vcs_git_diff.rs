//! **Line hunks of a Verdant-hosted Git history (`vcs_git_diff.rs`, VE-90)**: the hunks `git diff`
//! gives between two blobs, so a reader of a Verdant history and a reader of its mirror see the
//! same change, line for line (AUTH-GIT-DIFF).
//!
//! The authority is Git 2.43.0's diff with its defaults, as its xdiff library computes it:
//! - Lines are records ending at and including `\n`. Before the Myers search, xdiff trims the
//!   common head and tail and sets aside lines with no match in the other file and lines matched
//!   too often inside runs of such lines (`xprepare.c`); the search is its bounded, bidirectional
//!   Myers split with its cost heuristics (`xdiffi.c`); each group of changed lines then slides
//!   to line up with the other file's changes or, failing that, to the place the indent
//!   heuristic scores best.
//! - Hunks carry three lines of context and merge when at most twice that apart, and each is
//!   headed by the nearest earlier old line that starts with a letter, `_` or `$` (`xemit.c`).
//! - A file with a NUL in its first 8000 bytes is binary and carries no hunks
//!   (`xdiff-interface.c`).
//!
//! Git's constants are data, in `catalogs/git/git-diff.json`, under the names Git gives them.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// `AUTH-GIT-DIFF` catalog bytes: Git 2.43.0's diff defaults, xdiff and diffcore constants.
pub const LOCKED_GIT_DIFF_JSON: &str = crate::standards::EMBEDDED_GIT_DIFF_JSON;

/// xdiff's constants, by the names xdiff gives them.
#[allow(non_snake_case)]
pub(super) struct Xdiff {
    XDL_MAX_COST_MIN: i64,
    XDL_HEUR_MIN_COST: i64,
    XDL_SNAKE_CNT: i64,
    XDL_K_HEUR: i64,
    XDL_MAX_EQLIMIT: i64,
    XDL_SIMSCAN_WINDOW: i64,
    XDL_KPDIS_RUN: i64,
    MAX_INDENT: i64,
    MAX_BLANKS: i64,
    INDENT_HEURISTIC_MAX_SLIDING: i64,
    START_OF_FILE_PENALTY: i64,
    END_OF_FILE_PENALTY: i64,
    TOTAL_BLANK_WEIGHT: i64,
    POST_BLANK_WEIGHT: i64,
    RELATIVE_INDENT_PENALTY: i64,
    RELATIVE_INDENT_WITH_BLANK_PENALTY: i64,
    RELATIVE_OUTDENT_PENALTY: i64,
    RELATIVE_OUTDENT_WITH_BLANK_PENALTY: i64,
    RELATIVE_DEDENT_PENALTY: i64,
    RELATIVE_DEDENT_WITH_BLANK_PENALTY: i64,
    INDENT_WEIGHT: i64,
    TAB_WIDTH: i64,
    FUNC_LINE_BYTES: usize,
    HUNK_HEADER_BYTES: usize,
}

/// git-diff(1)'s defaults that the diff of two trees reads.
pub(super) struct Defaults {
    pub(super) context_lines: i64,
    pub(super) rename_score: u32,
    pub(super) max_score: u32,
    pub(super) basename_factor: f64,
    pub(super) identical_alternatives: usize,
    pub(super) percent: u32,
    pub(super) rename_limit: usize,
    pub(super) candidates_per_destination: usize,
    pub(super) binary_sniff_bytes: usize,
}

/// `diffcore-delta.c`'s span hash.
pub(super) struct Spanhash {
    pub(super) chunk_bytes: u32,
    pub(super) hash_base: u32,
    pub(super) accum_shift: u32,
    pub(super) accum_carry: u32,
    pub(super) accum_multiplier: u32,
}

/// The locked `AUTH-GIT-DIFF` catalog's numbers.
pub(super) struct Catalog {
    pub(super) defaults: Defaults,
    pub(super) xdiff: Xdiff,
    pub(super) spanhash: Spanhash,
}

/// The locked catalog, read once.
pub(super) fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_slice(LOCKED_GIT_DIFF_JSON.as_bytes())
            .unwrap_or_else(|e| unreachable!("catalogs/git/git-diff.json is locked: {e}"));
        let n = |sec: &str, key: &str| -> i64 {
            v[sec][key]
                .as_i64()
                .unwrap_or_else(|| unreachable!("catalogs/git/git-diff.json names {sec}.{key}"))
        };
        let u = |sec: &str, key: &str| usize::try_from(n(sec, key)).unwrap_or_default();
        let w = |sec: &str, key: &str| u32::try_from(n(sec, key)).unwrap_or_default();
        Catalog {
            defaults: Defaults {
                context_lines: n("defaults", "contextLines"),
                rename_score: w("defaults", "renameScore"),
                max_score: w("defaults", "maxScore"),
                basename_factor: v["defaults"]["basenameFactor"].as_f64().unwrap_or_default(),
                identical_alternatives: u("defaults", "identicalAlternatives"),
                percent: w("defaults", "percent"),
                rename_limit: u("defaults", "renameLimit"),
                candidates_per_destination: u("defaults", "candidatesPerDestination"),
                binary_sniff_bytes: u("defaults", "binarySniffBytes"),
            },
            xdiff: Xdiff {
                XDL_MAX_COST_MIN: n("xdiff", "XDL_MAX_COST_MIN"),
                XDL_HEUR_MIN_COST: n("xdiff", "XDL_HEUR_MIN_COST"),
                XDL_SNAKE_CNT: n("xdiff", "XDL_SNAKE_CNT"),
                XDL_K_HEUR: n("xdiff", "XDL_K_HEUR"),
                XDL_MAX_EQLIMIT: n("xdiff", "XDL_MAX_EQLIMIT"),
                XDL_SIMSCAN_WINDOW: n("xdiff", "XDL_SIMSCAN_WINDOW"),
                XDL_KPDIS_RUN: n("xdiff", "XDL_KPDIS_RUN"),
                MAX_INDENT: n("xdiff", "MAX_INDENT"),
                MAX_BLANKS: n("xdiff", "MAX_BLANKS"),
                INDENT_HEURISTIC_MAX_SLIDING: n("xdiff", "INDENT_HEURISTIC_MAX_SLIDING"),
                START_OF_FILE_PENALTY: n("xdiff", "START_OF_FILE_PENALTY"),
                END_OF_FILE_PENALTY: n("xdiff", "END_OF_FILE_PENALTY"),
                TOTAL_BLANK_WEIGHT: n("xdiff", "TOTAL_BLANK_WEIGHT"),
                POST_BLANK_WEIGHT: n("xdiff", "POST_BLANK_WEIGHT"),
                RELATIVE_INDENT_PENALTY: n("xdiff", "RELATIVE_INDENT_PENALTY"),
                RELATIVE_INDENT_WITH_BLANK_PENALTY: n(
                    "xdiff",
                    "RELATIVE_INDENT_WITH_BLANK_PENALTY",
                ),
                RELATIVE_OUTDENT_PENALTY: n("xdiff", "RELATIVE_OUTDENT_PENALTY"),
                RELATIVE_OUTDENT_WITH_BLANK_PENALTY: n(
                    "xdiff",
                    "RELATIVE_OUTDENT_WITH_BLANK_PENALTY",
                ),
                RELATIVE_DEDENT_PENALTY: n("xdiff", "RELATIVE_DEDENT_PENALTY"),
                RELATIVE_DEDENT_WITH_BLANK_PENALTY: n(
                    "xdiff",
                    "RELATIVE_DEDENT_WITH_BLANK_PENALTY",
                ),
                INDENT_WEIGHT: n("xdiff", "INDENT_WEIGHT"),
                TAB_WIDTH: n("xdiff", "TAB_WIDTH"),
                FUNC_LINE_BYTES: u("xdiff", "FUNC_LINE_BYTES"),
                HUNK_HEADER_BYTES: u("xdiff", "HUNK_HEADER_BYTES"),
            },
            spanhash: Spanhash {
                chunk_bytes: w("spanhash", "chunkBytes"),
                hash_base: w("spanhash", "hashBase"),
                accum_shift: w("spanhash", "accumShift"),
                accum_carry: w("spanhash", "accumCarry"),
                accum_multiplier: w("spanhash", "accumMultiplier"),
            },
        }
    })
}

fn xd() -> &'static Xdiff {
    &catalog().xdiff
}

/// One line of a hunk: `op` is `" "`, `"-"` or `"+"`, `text` the line without its `\n`, and
/// `noEol` marks the file's last line when it has no `\n`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHunkLine {
    /// `" "`, `"-"` or `"+"`.
    pub op: String,
    /// The line, without its `\n`.
    pub text: String,
    /// The file ends on this line with no `\n` (`\ No newline at end of file`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_eol: bool,
    /// The line's bytes in lowercase hex when they are not UTF-8, so `text` is never lossy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hex: Option<String>,
}

/// A unified-format hunk: 1-based starts, an empty range starting at the line before it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHunk {
    /// First old line (the line before an empty range).
    pub old_start: usize,
    /// Old lines in the hunk.
    pub old_count: usize,
    /// First new line (the line before an empty range).
    pub new_start: usize,
    /// New lines in the hunk.
    pub new_count: usize,
    /// The function line `git diff` writes after the ranges, empty when it writes none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub section: String,
    /// The hunk's lines in order.
    pub lines: Vec<GitHunkLine>,
}

/// The indices `0..n` ordered by `cmp`, ties by index. Every sort of the diff goes through this
/// one function, so the WebAssembly build carries one sort.
pub(super) fn ranked(n: usize, cmp: &dyn Fn(usize, usize) -> std::cmp::Ordering) -> Vec<usize> {
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_unstable_by(|&x, &y| cmp(x, y).then(x.cmp(&y)));
    order
}

/// A file's records: each line with its `\n`, the last one possibly without.
fn records(bytes: &[u8]) -> Vec<&[u8]> {
    bytes.split_inclusive(|&c| c == b'\n').collect()
}

/// `buffer_is_binary`: a NUL in the first 8000 bytes.
pub(super) fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(catalog().defaults.binary_sniff_bytes)].contains(&0)
}

/// `xdl_bogosqrt`.
fn bogosqrt(mut n: i64) -> i64 {
    let mut i = 1;
    while n > 0 {
        i <<= 1;
        n >>= 1 + 1;
    }
    i
}

/// One side of a diff, as xdiff prepares it.
struct Side {
    /// Class of each record.
    ha: Vec<usize>,
    /// Changed flags, offset by one so `rchg[0]` and `rchg[n + 1]` are the sentinels.
    rchg: Vec<bool>,
    /// Records kept for the search, by index.
    rindex: Vec<usize>,
    /// Their classes.
    rha: Vec<usize>,
}

impl Side {
    fn changed(&self, i: i64) -> bool {
        usize::try_from(i + 1)
            .ok()
            .and_then(|j| self.rchg.get(j))
            .copied()
            .unwrap_or(false)
    }
    fn set(&mut self, i: usize, v: bool) {
        self.rchg[i + 1] = v;
    }
    fn n(&self) -> i64 {
        self.ha.len() as i64
    }
}

/// `xdl_clean_mmatch`: whether a multiply-matched line sits inside runs of unmatched lines.
fn clean_mmatch(dis: &[u8], i: i64, mut s: i64, mut e: i64) -> bool {
    let x = xd();
    if i - s > x.XDL_SIMSCAN_WINDOW {
        s = i - x.XDL_SIMSCAN_WINDOW;
    }
    if e - i > x.XDL_SIMSCAN_WINDOW {
        e = i + x.XDL_SIMSCAN_WINDOW;
    }
    let two = 1 + 1;
    let (mut rdis0, mut rpdis0) = (0i64, 1i64);
    let mut r = 1;
    while i - r >= s {
        match dis[(i - r) as usize] {
            0 => rdis0 += 1,
            d if d == two => rpdis0 += 1,
            _ => break,
        }
        r += 1;
    }
    if rdis0 == 0 {
        return false;
    }
    let (mut rdis1, mut rpdis1) = (0i64, 1i64);
    r = 1;
    while i + r <= e {
        match dis[(i + r) as usize] {
            0 => rdis1 += 1,
            d if d == two => rpdis1 += 1,
            _ => break,
        }
        r += 1;
    }
    if rdis1 == 0 {
        return false;
    }
    rdis1 += rdis0;
    rpdis1 += rpdis0;
    rpdis1 * x.XDL_KPDIS_RUN < rpdis1 + rdis1
}

/// `xdl_prepare_env` for Myers: classes, trimmed ends, and the records kept for the search.
fn prepare(a: &[&[u8]], b: &[&[u8]]) -> (Side, Side) {
    // Equal records share a class (`xdl_classify_record`); records are ranked by their bytes.
    let all: Vec<&[u8]> = a.iter().chain(b.iter()).copied().collect();
    let order = ranked(all.len(), &|x, y| all[x].cmp(all[y]));
    let mut class = vec![0usize; all.len()];
    let mut count: Vec<(i64, i64)> = Vec::new();
    for (k, &r) in order.iter().enumerate() {
        if k == 0 || all[order[k - 1]] != all[r] {
            count.push((0, 0));
        }
        class[r] = count.len() - 1;
        if r < a.len() {
            count[class[r]].0 += 1;
        } else {
            count[class[r]].1 += 1;
        }
    }
    let ha = [class[..a.len()].to_vec(), class[a.len()..].to_vec()];
    let [ha1, ha2] = ha;
    let (n1, n2) = (ha1.len(), ha2.len());
    // xdl_trim_ends
    let lim = n1.min(n2);
    let mut start = 0;
    while start < lim && ha1[start] == ha2[start] {
        start += 1;
    }
    let mut tail = 0;
    while tail < lim - start && ha1[n1 - 1 - tail] == ha2[n2 - 1 - tail] {
        tail += 1;
    }
    let (dend1, dend2) = (n1 as i64 - tail as i64 - 1, n2 as i64 - tail as i64 - 1);
    // xdl_cleanup_records
    let x = xd();
    let two = 1 + 1;
    let dis_of = |ha: &[usize], dend: i64, other: &dyn Fn(usize) -> i64| -> Vec<u8> {
        let mlim = bogosqrt(ha.len() as i64).min(x.XDL_MAX_EQLIMIT);
        let mut dis = vec![0u8; ha.len() + 1];
        let mut i = start as i64;
        while i <= dend {
            let nm = other(ha[i as usize]);
            dis[i as usize] = if nm == 0 {
                0
            } else if nm >= mlim {
                two
            } else {
                1
            };
            i += 1;
        }
        dis
    };
    let dis1 = dis_of(&ha1, dend1, &|c| count[c].1);
    let dis2 = dis_of(&ha2, dend2, &|c| count[c].0);
    let keep = |ha: Vec<usize>, dis: &[u8], dend: i64| -> Side {
        let mut s = Side {
            rchg: vec![false; ha.len() + two as usize],
            rindex: Vec::new(),
            rha: Vec::new(),
            ha,
        };
        let mut i = start as i64;
        while i <= dend {
            let d = dis[i as usize];
            if d == 1 || (d == two && !clean_mmatch(dis, i, start as i64, dend)) {
                s.rindex.push(i as usize);
                s.rha.push(s.ha[i as usize]);
            } else {
                s.set(i as usize, true);
            }
            i += 1;
        }
        s
    };
    (keep(ha1, &dis1, dend1), keep(ha2, &dis2, dend2))
}

/// A split point of `xdl_split`, with whether each half must be searched minimally.
struct Split {
    i1: i64,
    i2: i64,
    min_lo: bool,
    min_hi: bool,
}

/// The search state of `xdl_do_diff`: forward and backward diagonals, and the cost bound.
struct Search<'a> {
    ha1: &'a [usize],
    ha2: &'a [usize],
    kvdf: Vec<i64>,
    kvdb: Vec<i64>,
    base: i64,
    mxcost: i64,
}

impl Search<'_> {
    fn f(&mut self, d: i64) -> &mut i64 {
        &mut self.kvdf[(d + self.base) as usize]
    }
    fn b(&mut self, d: i64) -> &mut i64 {
        &mut self.kvdb[(d + self.base) as usize]
    }
    fn eq(&self, i1: i64, i2: i64) -> bool {
        self.ha1[i1 as usize] == self.ha2[i2 as usize]
    }

    /// `xdl_split`.
    #[allow(clippy::too_many_lines)]
    fn split(&mut self, off1: i64, lim1: i64, off2: i64, lim2: i64, need_min: bool) -> Split {
        let x = xd();
        let (dmin, dmax) = (off1 - lim2, lim1 - off2);
        let (fmid, bmid) = (off1 - off2, lim1 - lim2);
        let odd = (fmid - bmid) & 1 != 0;
        let (mut fmin, mut fmax, mut bmin, mut bmax) = (fmid, fmid, bmid, bmid);
        *self.f(fmid) = off1;
        *self.b(bmid) = lim1;
        let mut ec = 1i64;
        loop {
            let mut got_snake = false;
            if fmin > dmin {
                fmin -= 1;
                *self.f(fmin - 1) = -1;
            } else {
                fmin += 1;
            }
            if fmax < dmax {
                fmax += 1;
                *self.f(fmax + 1) = -1;
            } else {
                fmax -= 1;
            }
            let mut d = fmax;
            while d >= fmin {
                let (lo, hi) = (*self.f(d - 1), *self.f(d + 1));
                let mut i1 = if lo >= hi { lo + 1 } else { hi };
                let prev1 = i1;
                let mut i2 = i1 - d;
                while i1 < lim1 && i2 < lim2 && self.eq(i1, i2) {
                    i1 += 1;
                    i2 += 1;
                }
                if i1 - prev1 > x.XDL_SNAKE_CNT {
                    got_snake = true;
                }
                *self.f(d) = i1;
                if odd && bmin <= d && d <= bmax && *self.b(d) <= i1 {
                    return Split {
                        i1,
                        i2,
                        min_lo: true,
                        min_hi: true,
                    };
                }
                d -= 1 + 1;
            }
            if bmin > dmin {
                bmin -= 1;
                *self.b(bmin - 1) = i64::MAX;
            } else {
                bmin += 1;
            }
            if bmax < dmax {
                bmax += 1;
                *self.b(bmax + 1) = i64::MAX;
            } else {
                bmax -= 1;
            }
            d = bmax;
            while d >= bmin {
                let (lo, hi) = (*self.b(d - 1), *self.b(d + 1));
                let mut i1 = if lo < hi { lo } else { hi - 1 };
                let prev1 = i1;
                let mut i2 = i1 - d;
                while i1 > off1 && i2 > off2 && self.eq(i1 - 1, i2 - 1) {
                    i1 -= 1;
                    i2 -= 1;
                }
                if prev1 - i1 > x.XDL_SNAKE_CNT {
                    got_snake = true;
                }
                *self.b(d) = i1;
                if !odd && fmin <= d && d <= fmax && i1 <= *self.f(d) {
                    return Split {
                        i1,
                        i2,
                        min_lo: true,
                        min_hi: true,
                    };
                }
                d -= 1 + 1;
            }
            if need_min {
                ec += 1;
                continue;
            }
            if got_snake && ec > x.XDL_HEUR_MIN_COST {
                let mut best = 0;
                let mut at = (0, 0);
                d = fmax;
                while d >= fmin {
                    let dd = (d - fmid).abs();
                    let i1 = *self.f(d);
                    let i2 = i1 - d;
                    let v = (i1 - off1) + (i2 - off2) - dd;
                    if v > x.XDL_K_HEUR * ec
                        && v > best
                        && off1 + x.XDL_SNAKE_CNT <= i1
                        && i1 < lim1
                        && off2 + x.XDL_SNAKE_CNT <= i2
                        && i2 < lim2
                    {
                        let mut k = 1;
                        while self.eq(i1 - k, i2 - k) {
                            if k == x.XDL_SNAKE_CNT {
                                best = v;
                                at = (i1, i2);
                                break;
                            }
                            k += 1;
                        }
                    }
                    d -= 1 + 1;
                }
                if best > 0 {
                    return Split {
                        i1: at.0,
                        i2: at.1,
                        min_lo: true,
                        min_hi: false,
                    };
                }
                d = bmax;
                while d >= bmin {
                    let dd = (d - bmid).abs();
                    let i1 = *self.b(d);
                    let i2 = i1 - d;
                    let v = (lim1 - i1) + (lim2 - i2) - dd;
                    if v > x.XDL_K_HEUR * ec
                        && v > best
                        && off1 < i1
                        && i1 <= lim1 - x.XDL_SNAKE_CNT
                        && off2 < i2
                        && i2 <= lim2 - x.XDL_SNAKE_CNT
                    {
                        let mut k = 0;
                        while self.eq(i1 + k, i2 + k) {
                            if k == x.XDL_SNAKE_CNT - 1 {
                                best = v;
                                at = (i1, i2);
                                break;
                            }
                            k += 1;
                        }
                    }
                    d -= 1 + 1;
                }
                if best > 0 {
                    return Split {
                        i1: at.0,
                        i2: at.1,
                        min_lo: false,
                        min_hi: true,
                    };
                }
            }
            if ec >= self.mxcost {
                let (mut fbest, mut fbest1) = (-1i64, -1i64);
                d = fmax;
                while d >= fmin {
                    let mut i1 = (*self.f(d)).min(lim1);
                    let mut i2 = i1 - d;
                    if lim2 < i2 {
                        i1 = lim2 + d;
                        i2 = lim2;
                    }
                    if fbest < i1 + i2 {
                        fbest = i1 + i2;
                        fbest1 = i1;
                    }
                    d -= 1 + 1;
                }
                let (mut bbest, mut bbest1) = (i64::MAX, i64::MAX);
                d = bmax;
                while d >= bmin {
                    let mut i1 = off1.max(*self.b(d));
                    let mut i2 = i1 - d;
                    if i2 < off2 {
                        i1 = off2 + d;
                        i2 = off2;
                    }
                    if i1 + i2 < bbest {
                        bbest = i1 + i2;
                        bbest1 = i1;
                    }
                    d -= 1 + 1;
                }
                return if (lim1 + lim2) - bbest < fbest - (off1 + off2) {
                    Split {
                        i1: fbest1,
                        i2: fbest - fbest1,
                        min_lo: true,
                        min_hi: false,
                    }
                } else {
                    Split {
                        i1: bbest1,
                        i2: bbest - bbest1,
                        min_lo: false,
                        min_hi: true,
                    }
                };
            }
            ec += 1;
        }
    }

    /// `xdl_recs_cmp`: marks the changed records of both sides inside the box.
    fn compare(
        &mut self,
        s1: &mut Side,
        s2: &mut Side,
        box_: (i64, i64, i64, i64),
        need_min: bool,
    ) {
        let mut stack = vec![(box_, need_min)];
        while let Some(((mut off1, mut lim1, mut off2, mut lim2), need_min)) = stack.pop() {
            while off1 < lim1 && off2 < lim2 && self.eq(off1, off2) {
                off1 += 1;
                off2 += 1;
            }
            while off1 < lim1 && off2 < lim2 && self.eq(lim1 - 1, lim2 - 1) {
                lim1 -= 1;
                lim2 -= 1;
            }
            if off1 == lim1 {
                for i in off2..lim2 {
                    let r = s2.rindex[i as usize];
                    s2.set(r, true);
                }
            } else if off2 == lim2 {
                for i in off1..lim1 {
                    let r = s1.rindex[i as usize];
                    s1.set(r, true);
                }
            } else {
                let spl = self.split(off1, lim1, off2, lim2, need_min);
                // The low half is searched first in xdiff; the order does not change the marks.
                stack.push(((spl.i1, lim1, spl.i2, lim2), spl.min_hi));
                stack.push(((off1, spl.i1, off2, spl.i2), spl.min_lo));
            }
        }
    }
}

/// A group of changed records, `start..end`.
#[derive(Clone, Copy)]
struct Group {
    start: i64,
    end: i64,
}

fn group_init(s: &Side) -> Group {
    let mut end = 0;
    while s.changed(end) {
        end += 1;
    }
    Group { start: 0, end }
}

fn group_next(s: &Side, g: &mut Group) -> bool {
    if g.end == s.n() {
        return false;
    }
    g.start = g.end + 1;
    g.end = g.start;
    while s.changed(g.end) {
        g.end += 1;
    }
    true
}

fn group_previous(s: &Side, g: &mut Group) -> bool {
    if g.start == 0 {
        return false;
    }
    g.end = g.start - 1;
    g.start = g.end;
    while s.changed(g.start - 1) {
        g.start -= 1;
    }
    true
}

fn slide_down(s: &mut Side, g: &mut Group) -> bool {
    if g.end < s.n() && s.ha[g.start as usize] == s.ha[g.end as usize] {
        s.set(g.start as usize, false);
        s.set(g.end as usize, true);
        g.start += 1;
        g.end += 1;
        while s.changed(g.end) {
            g.end += 1;
        }
        true
    } else {
        false
    }
}

fn slide_up(s: &mut Side, g: &mut Group) -> bool {
    if g.start > 0 && s.ha[(g.start - 1) as usize] == s.ha[(g.end - 1) as usize] {
        g.start -= 1;
        g.end -= 1;
        s.set(g.start as usize, true);
        s.set(g.end as usize, false);
        while s.changed(g.start - 1) {
            g.start -= 1;
        }
        true
    } else {
        false
    }
}

/// `get_indent`: a line's indent with tabs to the next stop, or -1 for a blank line.
fn indent(rec: &[u8]) -> i64 {
    let x = xd();
    let mut ret = 0;
    for &c in rec {
        if !c.is_ascii_whitespace() && c != b'\x0b' {
            return ret;
        }
        if c == b' ' {
            ret += 1;
        } else if c == b'\t' {
            ret += x.TAB_WIDTH - ret % x.TAB_WIDTH;
        }
        if ret >= x.MAX_INDENT {
            return x.MAX_INDENT;
        }
    }
    -1
}

#[derive(Default)]
struct Measure {
    end_of_file: bool,
    indent: i64,
    pre_blank: i64,
    pre_indent: i64,
    post_blank: i64,
    post_indent: i64,
}

/// `measure_split`.
fn measure(recs: &[&[u8]], split: i64) -> Measure {
    let x = xd();
    let n = recs.len() as i64;
    let mut m = Measure::default();
    if split >= n {
        m.end_of_file = true;
        m.indent = -1;
    } else {
        m.indent = indent(recs[split as usize]);
    }
    m.pre_indent = -1;
    let mut i = split - 1;
    while i >= 0 {
        m.pre_indent = indent(recs[i as usize]);
        if m.pre_indent != -1 {
            break;
        }
        m.pre_blank += 1;
        if m.pre_blank == x.MAX_BLANKS {
            m.pre_indent = 0;
            break;
        }
        i -= 1;
    }
    m.post_indent = -1;
    i = split + 1;
    while i < n {
        m.post_indent = indent(recs[i as usize]);
        if m.post_indent != -1 {
            break;
        }
        m.post_blank += 1;
        if m.post_blank == x.MAX_BLANKS {
            m.post_indent = 0;
            break;
        }
        i += 1;
    }
    m
}

/// `score_add_split`: adds a split's (effective indent, penalty).
fn score(m: &Measure, s: &mut (i64, i64)) {
    let x = xd();
    if m.pre_indent == -1 && m.pre_blank == 0 {
        s.1 += x.START_OF_FILE_PENALTY;
    }
    if m.end_of_file {
        s.1 += x.END_OF_FILE_PENALTY;
    }
    let post_blank = if m.indent == -1 { 1 + m.post_blank } else { 0 };
    let total_blank = m.pre_blank + post_blank;
    s.1 += x.TOTAL_BLANK_WEIGHT * total_blank;
    s.1 += x.POST_BLANK_WEIGHT * post_blank;
    let ind = if m.indent != -1 {
        m.indent
    } else {
        m.post_indent
    };
    let any_blanks = total_blank != 0;
    s.0 += ind;
    if ind == -1 || m.pre_indent == -1 {
    } else if ind > m.pre_indent {
        s.1 += if any_blanks {
            x.RELATIVE_INDENT_WITH_BLANK_PENALTY
        } else {
            x.RELATIVE_INDENT_PENALTY
        };
    } else if ind == m.pre_indent {
    } else if m.post_indent != -1 && m.post_indent > ind {
        s.1 += if any_blanks {
            x.RELATIVE_OUTDENT_WITH_BLANK_PENALTY
        } else {
            x.RELATIVE_OUTDENT_PENALTY
        };
    } else {
        s.1 += if any_blanks {
            x.RELATIVE_DEDENT_WITH_BLANK_PENALTY
        } else {
            x.RELATIVE_DEDENT_PENALTY
        };
    }
}

/// `score_cmp`: negative when `a` is the better split.
fn score_cmp(a: (i64, i64), b: (i64, i64)) -> i64 {
    xd().INDENT_WEIGHT * i64::from(a.0.cmp(&b.0) as i8) + (a.1 - b.1)
}

/// `xdl_change_compact` with the indent heuristic.
fn compact(s: &mut Side, o: &mut Side, recs: &[&[u8]]) {
    let x = xd();
    let mut g = group_init(s);
    let mut go = group_init(o);
    loop {
        if g.end != g.start {
            let mut earliest_end;
            let mut end_matching_other;
            let mut groupsize;
            loop {
                groupsize = g.end - g.start;
                end_matching_other = -1;
                while slide_up(s, &mut g) {
                    group_previous(o, &mut go);
                }
                earliest_end = g.end;
                if go.end > go.start {
                    end_matching_other = g.end;
                }
                while slide_down(s, &mut g) {
                    group_next(o, &mut go);
                    if go.end > go.start {
                        end_matching_other = g.end;
                    }
                }
                if groupsize == g.end - g.start {
                    break;
                }
            }
            if g.end == earliest_end {
            } else if end_matching_other != -1 {
                while go.end == go.start {
                    slide_up(s, &mut g);
                    group_previous(o, &mut go);
                }
            } else {
                let mut shift = earliest_end
                    .max(g.end - groupsize - 1)
                    .max(g.end - x.INDENT_HEURISTIC_MAX_SLIDING);
                let mut best: Option<(i64, (i64, i64))> = None;
                while shift <= g.end {
                    let mut sc = (0, 0);
                    score(&measure(recs, shift), &mut sc);
                    score(&measure(recs, shift - groupsize), &mut sc);
                    if best.is_none_or(|(_, b)| score_cmp(sc, b) <= 0) {
                        best = Some((shift, sc));
                    }
                    shift += 1;
                }
                let best_shift = best.map_or(g.end, |(at, _)| at);
                while g.end > best_shift {
                    slide_up(s, &mut g);
                    group_previous(o, &mut go);
                }
            }
        }
        if !group_next(s, &mut g) {
            break;
        }
        group_next(o, &mut go);
    }
}

/// The changed records of each side, as `git diff` marks them.
fn mark(a: &[&[u8]], b: &[&[u8]]) -> (Side, Side) {
    let (mut s1, mut s2) = prepare(a, b);
    let (n1, n2) = (s1.rha.len() as i64, s2.rha.len() as i64);
    let ndiags = n1 + n2 + 1 + 1 + 1;
    let mxcost = bogosqrt(ndiags).max(xd().XDL_MAX_COST_MIN);
    let (rha1, rha2) = (std::mem::take(&mut s1.rha), std::mem::take(&mut s2.rha));
    let mut search = Search {
        ha1: &rha1,
        ha2: &rha2,
        kvdf: vec![0; ndiags as usize + 1],
        kvdb: vec![0; ndiags as usize + 1],
        base: n2 + 1,
        mxcost,
    };
    search.compare(&mut s1, &mut s2, (0, n1, 0, n2), false);
    compact(&mut s1, &mut s2, a);
    compact(&mut s2, &mut s1, b);
    (s1, s2)
}

fn line(op: &str, rec: &[u8]) -> GitHunkLine {
    let no_eol = !rec.ends_with(b"\n");
    let body = if no_eol { rec } else { &rec[..rec.len() - 1] };
    let (text, hex) = match std::str::from_utf8(body) {
        Ok(t) => (t.to_string(), None),
        Err(_) => (
            String::from_utf8_lossy(body).into_owned(),
            Some(body.iter().map(|b| format!("{b:02x}")).collect()),
        ),
    };
    GitHunkLine {
        op: op.to_string(),
        text,
        no_eol,
        hex,
    }
}

/// `def_ff`: a record that starts with a letter, `_` or `$`, cut to the function line's buffer
/// with trailing white space removed.
fn func_line(rec: &[u8]) -> Option<&[u8]> {
    let first = *rec.first()?;
    if !(first.is_ascii_alphabetic() || first == b'_' || first == b'$') {
        return None;
    }
    let mut cut = &rec[..rec.len().min(xd().FUNC_LINE_BYTES)];
    while let Some((&last, rest)) = cut.split_last() {
        if !(last.is_ascii_whitespace() || last == b'\x0b') {
            break;
        }
        cut = rest;
    }
    Some(cut)
}

/// The hunk header `xdl_format_hunk_hdr` writes, ranges included, for its byte budget.
fn header_len(oc: usize, os: usize, nc: usize, ns: usize) -> usize {
    let range = |s: usize, c: usize| {
        if c == 1 {
            s.to_string()
        } else {
            format!("{s},{c}")
        }
    };
    format!("@@ -{} +{} @@ ", range(os, oc), range(ns, nc)).len()
}

/// The unified hunks `git diff` gives from `old` to `new`, with its default context.
pub fn diff_lines(old: &[u8], new: &[u8]) -> Vec<GitHunk> {
    let (a, b) = (records(old), records(new));
    let (s1, s2) = mark(&a, &b);
    // xdl_build_script: (i1, i2, chg1, chg2) in order.
    let mut changes = Vec::new();
    let (mut i1, mut i2) = (0i64, 0i64);
    let (n1, n2) = (a.len() as i64, b.len() as i64);
    while i1 < n1 || i2 < n2 {
        if s1.changed(i1) || s2.changed(i2) {
            let (l1, l2) = (i1, i2);
            while s1.changed(i1) {
                i1 += 1;
            }
            while s2.changed(i2) {
                i2 += 1;
            }
            changes.push((l1, l2, i1 - l1, i2 - l2));
        } else {
            i1 += 1;
            i2 += 1;
        }
    }
    let ctx = catalog().defaults.context_lines;
    let (mut func, mut funclineprev): (&[u8], i64) = (&[], -1);
    let mut hunks = Vec::new();
    let mut c = 0;
    while c < changes.len() {
        let mut last = c;
        while last + 1 < changes.len() {
            let (p1, _, pc1, _) = changes[last];
            if changes[last + 1].0 - (p1 + pc1) > (1 + 1) * ctx {
                break;
            }
            last += 1;
        }
        let s1 = (changes[c].0 - ctx).max(0);
        let s2 = (changes[c].1 - ctx).max(0);
        let (l1, l2, lc1, lc2) = changes[last];
        let e1 = (l1 + lc1 + ctx).min(n1);
        let e2 = (l2 + lc2 + ctx).min(n2);
        let mut lines = Vec::new();
        let mut at = s1;
        for &(ci1, ci2, cc1, cc2) in &changes[c..=last] {
            while at < ci1 {
                lines.push(line(" ", a[at as usize]));
                at += 1;
            }
            for k in ci1..ci1 + cc1 {
                lines.push(line("-", a[k as usize]));
            }
            for k in ci2..ci2 + cc2 {
                lines.push(line("+", b[k as usize]));
            }
            at = ci1 + cc1;
        }
        while at < e1 {
            lines.push(line(" ", a[at as usize]));
            at += 1;
        }
        let (oc, nc) = ((e1 - s1) as usize, (e2 - s2) as usize);
        // `get_func_line` searches back from the line before the hunk to where the previous
        // hunk's search began, and keeps the previous function line when it finds none.
        let mut l = s1 - 1;
        while l != funclineprev && l >= 0 && l < n1 {
            if let Some(f) = func_line(a[l as usize]) {
                func = f;
                break;
            }
            l -= 1;
        }
        funclineprev = s1 - 1;
        let (old_start, new_start) = (
            if oc == 0 {
                s1 as usize
            } else {
                s1 as usize + 1
            },
            if nc == 0 {
                s2 as usize
            } else {
                s2 as usize + 1
            },
        );
        let room = xd()
            .HUNK_HEADER_BYTES
            .saturating_sub(header_len(oc, old_start, nc, new_start) + 1);
        hunks.push(GitHunk {
            old_start,
            old_count: oc,
            new_start,
            new_count: nc,
            section: String::from_utf8_lossy(&func[..func.len().min(room)]).into_owned(),
            lines,
        });
        c = last + 1;
    }
    hunks
}
