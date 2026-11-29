//! Verdant's own optimal-parse DEFLATE encoder for release capsules (`VE-91`,
//! `AUTH-DEFLATE-GZIP`).
//!
//! The capsule body stays an RFC 1952 gzip member of RFC 1951 DEFLATE blocks, so every reader
//! (the frame's `DecompressionStream`, `flate2`) decodes it unchanged; only the encoder's choices
//! differ. It finds, for every position, the nearest match of each length in the window, splits
//! the input where separate Huffman codes cost fewer bits, then re-parses each block by a
//! shortest path over the cost model of its own previous parse. That iterated cost model and the
//! block splitting follow Zopfli's method, learned from as a cited source; every number the format
//! and the method fix is read from the locked `catalogs/deflate/deflate-format.json`. Costs are
//! integer bit counts, so a native and a WebAssembly build emit the same bytes.

use std::sync::OnceLock;

/// `AUTH-DEFLATE-GZIP` catalog bytes: RFC 1951 and RFC 1952 tables and the encoder's parameters.
pub const LOCKED_DEFLATE_FORMAT_JSON: &str = crate::standards::EMBEDDED_DEFLATE_FORMAT_JSON;

/// A code-length repeat code of RFC 1951 §3.2.7.
#[derive(Clone, Copy)]
struct Repeat {
    symbol: u8,
    extra_bits: u32,
    min: usize,
    max: usize,
}

/// The locked catalog's numbers.
struct Format {
    window: usize,
    min_match: usize,
    max_match: usize,
    end_of_block: usize,
    length_code_first: usize,
    litlen_alphabet: usize,
    litlen_codes: usize,
    dist_alphabet: usize,
    dist_codes: usize,
    max_code_bits: u8,
    max_code_length_bits: u8,
    block_header_bits: u32,
    btype_fixed: u32,
    btype_dynamic: u32,
    btype_stored: u32,
    hlit_bits: u32,
    hdist_bits: u32,
    hclen_bits: u32,
    hlit_offset: usize,
    hdist_offset: usize,
    hclen_offset: usize,
    code_length_code_bits: u32,
    code_length_order: Vec<usize>,
    repeat_previous: Repeat,
    repeat_zero_short: Repeat,
    repeat_zero_long: Repeat,
    length_base: Vec<usize>,
    length_extra: Vec<u32>,
    dist_base: Vec<usize>,
    dist_extra: Vec<u32>,
    fixed_litlen: Vec<u8>,
    fixed_dist: Vec<u8>,
    stored_length_bits: u32,
    gzip_header: Vec<u8>,
    crc32_polynomial: u32,
    max_chain: usize,
    iterations: usize,
    split_min_symbols: usize,
    split_max_blocks: usize,
    split_points: usize,
    master_block_bytes: usize,
    hash_bits: u32,
    hash_shift: u32,
    /// Symbol index of every length `0..=max_match` (zero below `min_match`).
    len_sym: Vec<u8>,
    /// Symbol index of every distance `0..=window` (zero for zero).
    dist_sym: Vec<u8>,
}

fn format() -> &'static Format {
    static F: OnceLock<Format> = OnceLock::new();
    F.get_or_init(|| {
        let v: serde_json::Value =
            serde_json::from_str(LOCKED_DEFLATE_FORMAT_JSON).unwrap_or_else(|e| {
                unreachable!("catalogs/deflate/deflate-format.json is locked: {e}")
            });
        let n = |sec: &str, key: &str| -> u64 {
            v[sec][key].as_u64().unwrap_or_else(|| {
                unreachable!("catalogs/deflate/deflate-format.json names {sec}.{key}")
            })
        };
        let u = |sec: &str, key: &str| usize::try_from(n(sec, key)).unwrap_or_default();
        let w = |sec: &str, key: &str| u32::try_from(n(sec, key)).unwrap_or_default();
        let b = |sec: &str, key: &str| u8::try_from(n(sec, key)).unwrap_or_default();
        let list = |key: &str| -> Vec<u64> {
            v["deflate"][key]
                .as_array()
                .map(|a| a.iter().filter_map(serde_json::Value::as_u64).collect())
                .unwrap_or_default()
        };
        let repeat = |key: &str| {
            let r = &v["deflate"][key];
            let f = |k: &str| r[k].as_u64().unwrap_or_default();
            Repeat {
                symbol: u8::try_from(f("symbol")).unwrap_or_default(),
                extra_bits: u32::try_from(f("extraBits")).unwrap_or_default(),
                min: usize::try_from(f("min")).unwrap_or_default(),
                max: usize::try_from(f("max")).unwrap_or_default(),
            }
        };
        let to_usize = |x: Vec<u64>| -> Vec<usize> {
            x.into_iter()
                .map(|e| usize::try_from(e).unwrap_or_default())
                .collect()
        };
        let to_u32 = |x: Vec<u64>| -> Vec<u32> {
            x.into_iter()
                .map(|e| u32::try_from(e).unwrap_or_default())
                .collect()
        };
        let litlen_alphabet = u("deflate", "litLenAlphabet");
        let mut fixed_litlen = vec![0u8; litlen_alphabet];
        for range in v["deflate"]["fixedLitLenLengths"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let f = |k: &str| {
                usize::try_from(range[k].as_u64().unwrap_or_default()).unwrap_or_default()
            };
            let bits = u8::try_from(f("bits")).unwrap_or_default();
            for l in fixed_litlen.iter_mut().take(f("last") + 1).skip(f("first")) {
                *l = bits;
            }
        }
        let mtime = vec![0u8; u("gzip", "mtimeBytes")];
        let mut gzip_header = vec![
            b("gzip", "id1"),
            b("gzip", "id2"),
            b("gzip", "cmDeflate"),
            b("gzip", "flg"),
        ];
        gzip_header.extend_from_slice(&mtime);
        gzip_header.push(b("gzip", "xflMaximumCompression"));
        gzip_header.push(b("gzip", "osUnknown"));
        let length_base = to_usize(list("lengthBase"));
        let dist_base = to_usize(list("distBase"));
        let (min_match, max_match, window) = (
            u("deflate", "minMatch"),
            u("deflate", "maxMatch"),
            u("deflate", "windowBytes"),
        );
        let symbol_of = |bases: &[usize], x: usize| -> u8 {
            let s = bases
                .iter()
                .rposition(|&base| base <= x)
                .unwrap_or_default();
            u8::try_from(s).unwrap_or_default()
        };
        let len_sym = (0..=max_match)
            .map(|l| {
                if l < min_match {
                    0
                } else {
                    symbol_of(&length_base, l)
                }
            })
            .collect();
        let dist_sym = (0..=window)
            .map(|d| if d == 0 { 0 } else { symbol_of(&dist_base, d) })
            .collect();
        Format {
            window,
            min_match,
            max_match,
            end_of_block: u("deflate", "endOfBlock"),
            length_code_first: u("deflate", "lengthCodeFirst"),
            litlen_alphabet,
            litlen_codes: u("deflate", "litLenCodes"),
            dist_alphabet: u("deflate", "distAlphabet"),
            dist_codes: u("deflate", "distCodes"),
            max_code_bits: b("deflate", "maxCodeBits"),
            max_code_length_bits: b("deflate", "maxCodeLengthBits"),
            block_header_bits: w("deflate", "blockHeaderBits"),
            btype_fixed: u32::try_from(v["deflate"]["btype"]["fixed"].as_u64().unwrap_or_default())
                .unwrap_or_default(),
            btype_dynamic: u32::try_from(
                v["deflate"]["btype"]["dynamic"]
                    .as_u64()
                    .unwrap_or_default(),
            )
            .unwrap_or_default(),
            btype_stored: u32::try_from(
                v["deflate"]["btype"]["stored"].as_u64().unwrap_or_default(),
            )
            .unwrap_or_default(),
            hlit_bits: w("deflate", "hlitBits"),
            hdist_bits: w("deflate", "hdistBits"),
            hclen_bits: w("deflate", "hclenBits"),
            hlit_offset: u("deflate", "hlitOffset"),
            hdist_offset: u("deflate", "hdistOffset"),
            hclen_offset: u("deflate", "hclenOffset"),
            code_length_code_bits: w("deflate", "codeLengthCodeBits"),
            code_length_order: to_usize(list("codeLengthOrder")),
            repeat_previous: repeat("repeatPrevious"),
            repeat_zero_short: repeat("repeatZeroShort"),
            repeat_zero_long: repeat("repeatZeroLong"),
            length_base,
            length_extra: to_u32(list("lengthExtraBits")),
            dist_base,
            dist_extra: to_u32(list("distExtraBits")),
            fixed_litlen,
            fixed_dist: vec![b("deflate", "fixedDistBits"); u("deflate", "distAlphabet")],
            stored_length_bits: w("deflate", "storedLengthBits"),
            gzip_header,
            crc32_polynomial: w("gzip", "crc32Polynomial"),
            max_chain: u("encoder", "maxChainHits"),
            iterations: u("encoder", "iterations"),
            split_min_symbols: u("encoder", "blockSplitMinSymbols"),
            split_max_blocks: u("encoder", "blockSplitMaxBlocks"),
            split_points: u("encoder", "blockSplitSearchPoints"),
            master_block_bytes: u("encoder", "masterBlockBytes"),
            hash_bits: w("encoder", "hashBits"),
            hash_shift: w("encoder", "hashShift"),
            len_sym,
            dist_sym,
        }
    })
}

/// One LZ77 symbol: a literal byte (`dist == 0`, the byte in `len`) or a back-reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sym {
    len: u16,
    dist: u16,
}

impl Sym {
    fn bytes(self) -> usize {
        if self.dist == 0 {
            1
        } else {
            usize::from(self.len)
        }
    }
}

/// For each position, the nearest distance that reaches each match length, as ascending
/// `(longest length, distance)` steps: lengths after the previous step up to `len` use `dist`.
struct Matches {
    start: Vec<u32>,
    steps: Vec<(u16, u16)>,
}

fn find_matches(f: &Format, data: &[u8]) -> Matches {
    let n = data.len();
    let mask = (1usize << f.hash_bits) - 1;
    let mut head = vec![u32::MAX; mask + 1];
    let mut prev = vec![u32::MAX; f.window];
    let mut start = Vec::with_capacity(n + 1);
    let mut steps = Vec::new();
    let mut h = 0usize;
    for &byte in data.iter().take(f.min_match - 1) {
        h = ((h << f.hash_shift) ^ usize::from(byte)) & mask;
    }
    for i in 0..n {
        start.push(u32::try_from(steps.len()).unwrap_or(u32::MAX));
        if i + f.min_match > n {
            continue;
        }
        h = ((h << f.hash_shift) ^ usize::from(data[i + f.min_match - 1])) & mask;
        let limit = (n - i).min(f.max_match);
        let mut best = f.min_match - 1;
        let mut cand = head[h];
        let mut chain = 0usize;
        while cand != u32::MAX && chain < f.max_chain {
            let c = cand as usize;
            let d = i - c;
            if d > f.window {
                break;
            }
            if data[c + best] == data[i + best] {
                let mut l = 0;
                while l < limit && data[c + l] == data[i + l] {
                    l += 1;
                }
                if l > best {
                    steps.push((
                        u16::try_from(l).unwrap_or(u16::MAX),
                        u16::try_from(d).unwrap_or(u16::MAX),
                    ));
                    best = l;
                    if l == limit {
                        break;
                    }
                }
            }
            let next = prev[c % f.window];
            if next == u32::MAX || (next as usize) >= c {
                break;
            }
            cand = next;
            chain += 1;
        }
        prev[i % f.window] = head[h];
        head[h] = u32::try_from(i).unwrap_or(u32::MAX);
    }
    start.push(u32::try_from(steps.len()).unwrap_or(u32::MAX));
    Matches { start, steps }
}

/// Length-limited Huffman code lengths by package-merge (Larmore and Hirschberg, 1990).
fn limited_lengths(freq: &[u32], max_bits: u8) -> Vec<u8> {
    let mut lens = vec![0u8; freq.len()];
    let mut syms: Vec<(u32, usize)> = freq
        .iter()
        .enumerate()
        .filter(|(_, &c)| c > 0)
        .map(|(i, &c)| (c, i))
        .collect();
    if syms.len() <= 1 {
        if let Some(&(_, s)) = syms.first() {
            lens[s] = 1;
        }
        return lens;
    }
    syms.sort_unstable();
    let n = syms.len();
    let leaves: Vec<(u64, Vec<u16>)> = (0..n)
        .map(|k| {
            (
                u64::from(syms[k].0),
                vec![u16::try_from(k).unwrap_or_default()],
            )
        })
        .collect();
    let mut cur = leaves.clone();
    for _ in 1..max_bits {
        let mut packages: Vec<(u64, Vec<u16>)> = cur
            .chunks_exact(1 + 1)
            .map(|pair| {
                let mut members = pair[0].1.clone();
                members.extend_from_slice(&pair[1].1);
                (pair[0].0 + pair[1].0, members)
            })
            .collect();
        let mut merged = Vec::with_capacity(n + packages.len());
        let (mut a, mut p) = (0, 0);
        while a < n || p < packages.len() {
            if p >= packages.len() || (a < n && leaves[a].0 <= packages[p].0) {
                merged.push(leaves[a].clone());
                a += 1;
            } else {
                merged.push(std::mem::take(&mut packages[p]));
                p += 1;
            }
        }
        cur = merged;
    }
    for node in cur.iter().take((n - 1) * (1 + 1)) {
        for &k in &node.1 {
            lens[syms[usize::from(k)].1] += 1;
        }
    }
    lens
}

/// RFC 1951 §3.2.2 canonical codes, bit-reversed for LSB-first emission.
fn canonical_codes(lens: &[u8]) -> Vec<u16> {
    let top = usize::from(lens.iter().copied().max().unwrap_or_default());
    let mut bl_count = vec![0u16; top + 1];
    for &l in lens.iter().filter(|&&l| l > 0) {
        bl_count[usize::from(l)] += 1;
    }
    let mut next = vec![0u16; top + 1];
    let mut code = 0u16;
    for bits in 1..=top {
        code = (code + bl_count[bits - 1]) << 1;
        next[bits] = code;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[usize::from(l)];
            next[usize::from(l)] += 1;
            c.reverse_bits() >> (u16::BITS - u32::from(l))
        })
        .collect()
}

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    nbits: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, bits: u32) {
        if bits == 0 {
            return;
        }
        self.acc |= u64::from(value) << self.nbits;
        self.nbits += bits;
        while self.nbits >= u8::BITS {
            self.out.push(self.acc.to_le_bytes()[0]);
            self.acc >>= u8::BITS;
            self.nbits -= u8::BITS;
        }
    }

    fn align(&mut self) {
        if self.nbits > 0 {
            self.out.push(self.acc.to_le_bytes()[0]);
            self.acc = 0;
            self.nbits = 0;
        }
    }

    fn bit_len(&self) -> usize {
        self.out.len() * u8::BITS as usize + self.nbits as usize
    }
}

/// Symbol counts of one block, with its end-of-block code.
fn counts(f: &Format, syms: &[Sym]) -> (Vec<u32>, Vec<u32>) {
    let mut ll = vec![0u32; f.litlen_alphabet];
    let mut dd = vec![0u32; f.dist_alphabet];
    for s in syms {
        if s.dist == 0 {
            ll[usize::from(s.len)] += 1;
        } else {
            ll[f.length_code_first + usize::from(f.len_sym[usize::from(s.len)])] += 1;
            dd[usize::from(f.dist_sym[usize::from(s.dist)])] += 1;
        }
    }
    ll[f.end_of_block] = 1;
    (ll, dd)
}

/// Code lengths of one dynamic block; both trees keep at least two codes (RFC 1951 §3.2.7).
fn tree_lengths(f: &Format, ll: &[u32], dd: &[u32]) -> (Vec<u8>, Vec<u8>) {
    let mut ll = ll[..f.litlen_codes].to_vec();
    let mut dd = dd[..f.dist_codes].to_vec();
    for t in [&mut ll, &mut dd] {
        let mut used = t.iter().filter(|&&c| c > 0).count();
        let mut k = 0;
        while used <= 1 {
            if t[k] == 0 {
                t[k] = 1;
                used += 1;
            }
            k += 1;
        }
    }
    (
        limited_lengths(&ll, f.max_code_bits),
        limited_lengths(&dd, f.max_code_bits),
    )
}

/// A dynamic block's header, ready to write, and its bit cost.
struct DynamicHeader {
    hlit: usize,
    hdist: usize,
    hclen: usize,
    cl_lens: Vec<u8>,
    rle: Vec<(u8, u32)>,
    bits: usize,
}

/// RFC 1951 §3.2.7: the run-length coded code lengths of both trees and their own code.
fn dynamic_header(f: &Format, ll_lens: &[u8], dd_lens: &[u8]) -> DynamicHeader {
    let hlit = ll_lens
        .iter()
        .rposition(|&l| l > 0)
        .map_or(0, |p| p + 1)
        .max(f.hlit_offset);
    let hdist = dd_lens
        .iter()
        .rposition(|&l| l > 0)
        .map_or(0, |p| p + 1)
        .max(f.hdist_offset);
    let seq: Vec<u8> = ll_lens[..hlit]
        .iter()
        .chain(&dd_lens[..hdist])
        .copied()
        .collect();
    let (rp, zs, zl) = (f.repeat_previous, f.repeat_zero_short, f.repeat_zero_long);
    let mut rle: Vec<(u8, u32)> = Vec::new();
    let mut i = 0;
    while i < seq.len() {
        let v = seq[i];
        let run = seq[i..].iter().take_while(|&&x| x == v).count();
        let mut left = run;
        if v == 0 {
            while left >= zl.min {
                let r = left.min(zl.max);
                rle.push((zl.symbol, u32::try_from(r - zl.min).unwrap_or_default()));
                left -= r;
            }
            if left >= zs.min {
                rle.push((zs.symbol, u32::try_from(left - zs.min).unwrap_or_default()));
                left = 0;
            }
        } else {
            rle.push((v, 0));
            left -= 1;
            while left >= rp.min {
                let r = left.min(rp.max);
                rle.push((rp.symbol, u32::try_from(r - rp.min).unwrap_or_default()));
                left -= r;
            }
        }
        rle.extend(std::iter::repeat_n((v, 0), left));
        i += run;
    }
    let mut cl_freq = vec![0u32; f.code_length_order.len()];
    for &(s, _) in &rle {
        cl_freq[usize::from(s)] += 1;
    }
    let cl_lens = limited_lengths(&cl_freq, f.max_code_length_bits);
    let hclen = f
        .code_length_order
        .iter()
        .rposition(|&k| cl_lens[k] > 0)
        .map_or(0, |p| p + 1)
        .max(f.hclen_offset);
    let mut bits = (f.block_header_bits + f.hlit_bits + f.hdist_bits + f.hclen_bits) as usize
        + f.code_length_code_bits as usize * hclen;
    for &(s, _) in &rle {
        bits += usize::from(cl_lens[usize::from(s)]) + repeat_extra_bits(f, s) as usize;
    }
    DynamicHeader {
        hlit,
        hdist,
        hclen,
        cl_lens,
        rle,
        bits,
    }
}

fn repeat_extra_bits(f: &Format, sym: u8) -> u32 {
    [f.repeat_previous, f.repeat_zero_short, f.repeat_zero_long]
        .iter()
        .find(|r| r.symbol == sym)
        .map_or(0, |r| r.extra_bits)
}

fn data_bits(f: &Format, syms: &[Sym], ll_lens: &[u8], dd_lens: &[u8]) -> usize {
    let mut bits = usize::from(ll_lens[f.end_of_block]);
    for s in syms {
        if s.dist == 0 {
            bits += usize::from(ll_lens[usize::from(s.len)]);
        } else {
            let ls = usize::from(f.len_sym[usize::from(s.len)]);
            let ds = usize::from(f.dist_sym[usize::from(s.dist)]);
            bits += usize::from(ll_lens[f.length_code_first + ls])
                + f.length_extra[ls] as usize
                + usize::from(dd_lens[ds])
                + f.dist_extra[ds] as usize;
        }
    }
    bits
}

/// The bit cost of one block coded dynamically.
fn dynamic_cost(f: &Format, syms: &[Sym]) -> usize {
    let (ll, dd) = counts(f, syms);
    let (ll_lens, dd_lens) = tree_lengths(f, &ll, &dd);
    dynamic_header(f, &ll_lens, &dd_lens).bits + data_bits(f, syms, &ll_lens, &dd_lens)
}

/// Integer bit costs of every literal, length and distance under one block's code lengths.
struct CostModel {
    lit: Vec<u32>,
    len: Vec<u32>,
    dist: Vec<u32>,
}

impl CostModel {
    fn from_lengths(f: &Format, ll_lens: &[u8], dd_lens: &[u8]) -> Self {
        let unused = u32::from(f.max_code_bits) + 1;
        let cost = |l: u8| if l == 0 { unused } else { u32::from(l) };
        let lit = ll_lens[..f.end_of_block].iter().map(|&l| cost(l)).collect();
        let len = (0..=f.max_match)
            .map(|l| {
                let s = usize::from(f.len_sym[l]);
                cost(ll_lens[f.length_code_first + s]) + f.length_extra[s]
            })
            .collect();
        let dist = (0..f.dist_codes)
            .map(|d| cost(dd_lens[d]) + f.dist_extra[d])
            .collect();
        Self { lit, len, dist }
    }

    fn from_symbols(f: &Format, syms: &[Sym]) -> Self {
        let (ll, dd) = counts(f, syms);
        let (ll_lens, dd_lens) = tree_lengths(f, &ll, &dd);
        Self::from_lengths(f, &ll_lens, &dd_lens)
    }
}

/// Shortest path over `data[from..to]`: the cheapest literal and match sequence under `model`.
fn optimal_parse(
    f: &Format,
    data: &[u8],
    m: &Matches,
    model: &CostModel,
    from: usize,
    to: usize,
) -> Vec<Sym> {
    let n = to - from;
    let mut cost = vec![u32::MAX; n + 1];
    let mut choice = vec![Sym { len: 0, dist: 0 }; n + 1];
    cost[0] = 0;
    for k in 0..n {
        let base = cost[k];
        let i = from + k;
        let lit = base + model.lit[usize::from(data[i])];
        if lit < cost[k + 1] {
            cost[k + 1] = lit;
            choice[k + 1] = Sym {
                len: u16::from(data[i]),
                dist: 0,
            };
        }
        let remaining = n - k;
        let mut lo = f.min_match;
        for &(len, dist) in &m.steps[m.start[i] as usize..m.start[i + 1] as usize] {
            let hi = usize::from(len).min(remaining);
            if hi < lo {
                break;
            }
            let dc = base + model.dist[usize::from(f.dist_sym[usize::from(dist)])];
            for l in lo..=hi {
                let c = dc + model.len[l];
                if c < cost[k + l] {
                    cost[k + l] = c;
                    choice[k + l] = Sym {
                        len: u16::try_from(l).unwrap_or(u16::MAX),
                        dist,
                    };
                }
            }
            lo = hi + 1;
        }
    }
    let mut out = Vec::new();
    let mut k = n;
    while k > 0 {
        let s = choice[k];
        out.push(s);
        k -= s.bytes();
    }
    out.reverse();
    out
}

/// The point of `syms[from..to]` where two separately coded blocks cost the fewest bits, searched
/// on a shrinking grid of candidates, if that beats coding the range as one block.
fn best_split(f: &Format, syms: &[Sym], from: usize, to: usize) -> Option<usize> {
    if to - from < f.split_min_symbols * (1 + 1) {
        return None;
    }
    let whole = dynamic_cost(f, &syms[from..to]);
    let (mut lo, mut hi) = (from + f.split_min_symbols, to - f.split_min_symbols);
    let mut best: Option<(usize, usize)> = None;
    loop {
        let step = ((hi - lo) / (f.split_points + 1)).max(1);
        let mut p = lo;
        while p <= hi {
            let c = dynamic_cost(f, &syms[from..p]) + dynamic_cost(f, &syms[p..to]);
            if best.is_none_or(|(_, bc)| c < bc) {
                best = Some((p, c));
            }
            p += step;
        }
        if step == 1 {
            break;
        }
        let centre = best.map_or(lo, |(bp, _)| bp);
        lo = centre.saturating_sub(step).max(from + f.split_min_symbols);
        hi = (centre + step).min(to - f.split_min_symbols);
    }
    best.filter(|&(_, c)| c < whole).map(|(p, _)| p)
}

/// Zopfli's block splitter: split the largest block not yet found unsplittable, until no block
/// gains from a split or the master block holds its most blocks. Returns the end of each block.
fn split_blocks(f: &Format, syms: &[Sym]) -> Vec<usize> {
    let mut ends = vec![syms.len()];
    let mut done = vec![false];
    while ends.len() < f.split_max_blocks {
        let start_of = |k: usize, ends: &[usize]| if k == 0 { 0 } else { ends[k - 1] };
        let Some(k) = (0..ends.len())
            .filter(|&k| !done[k])
            .max_by_key(|&k| (ends[k] - start_of(k, &ends), std::cmp::Reverse(k)))
        else {
            break;
        };
        match best_split(f, syms, start_of(k, &ends), ends[k]) {
            Some(p) => {
                ends.insert(k, p);
                done.insert(k, false);
            }
            None => done[k] = true,
        }
    }
    ends
}

fn write_stored(f: &Format, w: &mut BitWriter, data: &[u8], last: bool) {
    let max = usize::from(u16::MAX);
    let mut chunks = data.chunks(max).peekable();
    let mut first = true;
    while first || chunks.peek().is_some() {
        first = false;
        let c = chunks.next().unwrap_or_default();
        let fin = last && chunks.peek().is_none();
        w.put(u32::from(fin) | (f.btype_stored << 1), f.block_header_bits);
        w.align();
        let l = u32::try_from(c.len()).unwrap_or_default();
        w.put(l, f.stored_length_bits);
        w.put(!l & u32::from(u16::MAX), f.stored_length_bits);
        w.out.extend_from_slice(c);
    }
}

fn write_symbols(f: &Format, w: &mut BitWriter, syms: &[Sym], ll_lens: &[u8], dd_lens: &[u8]) {
    let ll_codes = canonical_codes(ll_lens);
    let dd_codes = canonical_codes(dd_lens);
    let put = |w: &mut BitWriter, codes: &[u16], lens: &[u8], s: usize| {
        w.put(u32::from(codes[s]), u32::from(lens[s]));
    };
    for s in syms {
        if s.dist == 0 {
            put(w, &ll_codes, ll_lens, usize::from(s.len));
        } else {
            let l = usize::from(s.len);
            let ls = usize::from(f.len_sym[l]);
            put(w, &ll_codes, ll_lens, f.length_code_first + ls);
            w.put(
                u32::try_from(l - f.length_base[ls]).unwrap_or_default(),
                f.length_extra[ls],
            );
            let d = usize::from(s.dist);
            let ds = usize::from(f.dist_sym[d]);
            put(w, &dd_codes, dd_lens, ds);
            w.put(
                u32::try_from(d - f.dist_base[ds]).unwrap_or_default(),
                f.dist_extra[ds],
            );
        }
    }
    put(w, &ll_codes, ll_lens, f.end_of_block);
}

/// Writes one block as whichever of stored, fixed or dynamic coding is smallest.
fn write_block(f: &Format, w: &mut BitWriter, syms: &[Sym], raw: &[u8], last: bool) {
    let (ll, dd) = counts(f, syms);
    let (ll_lens, dd_lens) = tree_lengths(f, &ll, &dd);
    let header = dynamic_header(f, &ll_lens, &dd_lens);
    let dynamic = header.bits + data_bits(f, syms, &ll_lens, &dd_lens);
    let fixed = f.block_header_bits as usize + data_bits(f, syms, &f.fixed_litlen, &f.fixed_dist);
    let byte = u8::BITS as usize;
    let pad = (byte - (w.bit_len() + f.block_header_bits as usize) % byte) % byte;
    let stored = raw.len().div_ceil(usize::from(u16::MAX)).max(1)
        * (f.block_header_bits + f.stored_length_bits * (1 + 1)) as usize
        + pad
        + byte * raw.len();
    if stored < dynamic && stored < fixed {
        write_stored(f, w, raw, last);
    } else if fixed <= dynamic {
        w.put(u32::from(last) | (f.btype_fixed << 1), f.block_header_bits);
        write_symbols(f, w, syms, &f.fixed_litlen, &f.fixed_dist);
    } else {
        w.put(
            u32::from(last) | (f.btype_dynamic << 1),
            f.block_header_bits,
        );
        let field = |x: usize| u32::try_from(x).unwrap_or_default();
        w.put(field(header.hlit - f.hlit_offset), f.hlit_bits);
        w.put(field(header.hdist - f.hdist_offset), f.hdist_bits);
        w.put(field(header.hclen - f.hclen_offset), f.hclen_bits);
        for &k in &f.code_length_order[..header.hclen] {
            w.put(u32::from(header.cl_lens[k]), f.code_length_code_bits);
        }
        let cl_codes = canonical_codes(&header.cl_lens);
        for &(s, extra) in &header.rle {
            let si = usize::from(s);
            w.put(u32::from(cl_codes[si]), u32::from(header.cl_lens[si]));
            w.put(extra, repeat_extra_bits(f, s));
        }
        write_symbols(f, w, syms, &ll_lens, &dd_lens);
    }
}

/// RFC 1951 DEFLATE stream of `data`, the smallest this encoder finds.
#[must_use]
pub fn deflate_optimal(data: &[u8]) -> Vec<u8> {
    let f = format();
    let mut w = BitWriter {
        out: Vec::new(),
        acc: 0,
        nbits: 0,
    };
    if data.is_empty() {
        w.put(1 | (f.btype_fixed << 1), f.block_header_bits);
        write_symbols(f, &mut w, &[], &f.fixed_litlen, &f.fixed_dist);
        w.align();
        return w.out;
    }
    let m = find_matches(f, data);
    let fixed_model = CostModel::from_lengths(f, &f.fixed_litlen, &f.fixed_dist);
    let masters: Vec<(usize, usize)> = (0..data.len())
        .step_by(f.master_block_bytes)
        .map(|from| (from, (from + f.master_block_bytes).min(data.len())))
        .collect();
    for (mi, &(master_from, master_to)) in masters.iter().enumerate() {
        let first = optimal_parse(f, data, &m, &fixed_model, master_from, master_to);
        let cuts = split_blocks(f, &first);
        let (mut sym_at, mut byte_at) = (0usize, master_from);
        for (b, &cut) in cuts.iter().enumerate() {
            let slice = &first[sym_at..cut];
            let (from, to) = (
                byte_at,
                byte_at + slice.iter().map(|s| s.bytes()).sum::<usize>(),
            );
            let mut best = slice.to_vec();
            let mut best_cost = dynamic_cost(f, &best);
            let mut current = best.clone();
            for _ in 0..f.iterations {
                let model = CostModel::from_symbols(f, &current);
                current = optimal_parse(f, data, &m, &model, from, to);
                let c = dynamic_cost(f, &current);
                if c < best_cost {
                    best_cost = c;
                    best.clone_from(&current);
                } else {
                    break;
                }
            }
            let last = mi + 1 == masters.len() && b + 1 == cuts.len();
            write_block(f, &mut w, &best, &data[from..to], last);
            sym_at = cut;
            byte_at = to;
        }
    }
    w.align();
    w.out
}

/// RFC 1952 §8 CRC-32 of `data`.
fn crc32(f: &Format, data: &[u8]) -> u32 {
    let table: Vec<u32> = (0..=u32::from(u8::MAX))
        .map(|i| {
            (0..u8::BITS).fold(i, |c, _| {
                if c & 1 != 0 {
                    f.crc32_polynomial ^ (c >> 1)
                } else {
                    c >> 1
                }
            })
        })
        .collect();
    !data.iter().fold(!0u32, |crc, &b| {
        table[usize::from((crc ^ u32::from(b)).to_le_bytes()[0])] ^ (crc >> u8::BITS)
    })
}

/// RFC 1952 gzip member around [`deflate_optimal`], with the header `flate2` writes at its best
/// level: no name, no modification time, XFL maximum compression, OS unknown.
#[must_use]
pub fn gzip_optimal(data: &[u8]) -> Vec<u8> {
    let f = format();
    let mut out = f.gzip_header.clone();
    out.extend_from_slice(&deflate_optimal(data));
    out.extend_from_slice(&crc32(f, data).to_le_bytes());
    // ISIZE is the input length modulo 2^32 (RFC 1952 §2.3.1), which the narrowing cast gives.
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::bufread::GzDecoder;
    use std::io::{Cursor, Read, Write};

    fn inflate(gz: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        GzDecoder::new(Cursor::new(gz))
            .read_to_end(&mut out)
            .expect("valid gzip");
        out
    }

    fn samples() -> Vec<Vec<u8>> {
        let mut lcg = 0x2545_F491u32;
        let noise: Vec<u8> = (0..70_000)
            .map(|_| {
                lcg = lcg.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (lcg >> 24) as u8
            })
            .collect();
        let text: Vec<u8> = (0..4000)
            .flat_map(|i| format!("export const v{i} = \"verdant-{}\";\n", i % 97).into_bytes())
            .collect();
        let mut mixed = text.clone();
        mixed.extend_from_slice(&noise);
        mixed.extend(std::iter::repeat_n(0u8, 100_000));
        mixed.extend_from_slice(&text[..9000]);
        vec![Vec::new(), vec![7], vec![0; 300_000], noise, text, mixed]
    }

    #[test]
    fn every_sample_inflates_back_byte_for_byte() {
        for s in samples() {
            assert_eq!(inflate(&gzip_optimal(&s)), s);
        }
    }

    #[test]
    fn the_same_input_always_packs_to_the_same_bytes() {
        let s = samples().pop().unwrap();
        assert_eq!(gzip_optimal(&s), gzip_optimal(&s));
    }

    #[test]
    fn it_is_no_larger_than_flate2_at_its_best_level() {
        for s in samples().into_iter().skip(3) {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            gz.write_all(&s).unwrap();
            let theirs = gz.finish().unwrap().len();
            let ours = gzip_optimal(&s).len();
            assert!(ours <= theirs, "{ours} > {theirs}");
        }
    }

    #[test]
    fn the_header_is_the_one_flate2_writes_at_its_best_level() {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        gz.write_all(b"verdant").unwrap();
        let theirs = gz.finish().unwrap();
        assert_eq!(gzip_optimal(b"verdant")[..10], theirs[..10]);
    }

    #[test]
    fn the_tables_are_rfc_1951s() {
        let f = format();
        assert_eq!(f.length_base.len(), 29);
        assert_eq!(f.dist_base.len(), 30);
        assert_eq!(usize::from(f.len_sym[258]), 28);
        assert_eq!(usize::from(f.dist_sym[32_768]), 29);
        assert_eq!(usize::from(f.dist_sym[257]), 16);
        assert_eq!(usize::from(f.dist_sym[256]), 15);
        assert_eq!(
            f.fixed_litlen
                .iter()
                .map(|&l| usize::from(l))
                .sum::<usize>(),
            144 * 8 + 112 * 9 + 24 * 7 + 8 * 8
        );
        assert_eq!(crc32(f, b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn package_merge_never_exceeds_the_bit_limit_and_stays_complete() {
        let fib: Vec<u32> = (0..40)
            .scan((1u32, 1u32), |st, _| {
                let v = st.0;
                *st = (st.1, st.0.saturating_add(st.1));
                Some(v)
            })
            .collect();
        let lens = limited_lengths(&fib, 15);
        assert!(lens.iter().all(|&l| l <= 15 && l > 0));
        let kraft: f64 = lens.iter().map(|&l| 0.5f64.powi(i32::from(l))).sum();
        assert!((kraft - 1.0).abs() < 1e-12, "kraft sum {kraft}");
    }
}
