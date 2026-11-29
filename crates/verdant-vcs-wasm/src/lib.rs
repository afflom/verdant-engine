//! In-browser writes to Verdant-hosted Git histories (`verdant-vcs-wasm`, VE-89).
//!
//! The forge page commits inside the browser with the engine's own VE-87 code. It moves a
//! history's pack into this module's memory once ([`vcs_open`] checks every object), reads files
//! for its gates ([`vcs_read`], [`vcs_list`]), diffs two commits as `git diff` does
//! ([`vcs_diff`], VE-90), commits ([`vcs_commit`] appends to the pack in
//! place), and takes the new capsule's Stitch shards one at a time ([`vcs_shard`]), so a large
//! history is never held twice. Buffers live in this module and are reached through the pointers
//! it returns, so the surface needs no `unsafe` block.
//!
//! A request is `<u32 LE json length><json><file bytes>`. A reply is `<u32 LE json length><json>`
//! and then any bytes the reply carries. A refused call replies `{refusal}` and returns 0.

use std::sync::Mutex;

use verdant_core::error::StitchCustodyError;
use verdant_core::vcs_git::{GitFileChange, OpenHistory, VerdantGitHistory};

static PACK: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static REQUEST: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static OUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static OPEN: Mutex<Option<OpenHistory>> = Mutex::new(None);

const LEN_BYTES: usize = std::mem::size_of::<u32>();

type Reply = Result<(serde_json::Value, Vec<u8>), StitchCustodyError>;

/// A refused request, in the engine's custody error.
fn refuse(detail: impl std::fmt::Display) -> StitchCustodyError {
    StitchCustodyError::PayloadDigestMismatch {
        detail: detail.to_string(),
    }
}

fn reserve(buf: &Mutex<Vec<u8>>, len: u32) -> u32 {
    let Ok(mut b) = buf.lock() else { return 0 };
    *b = vec![0; len as usize];
    b.as_ptr() as u32
}

/// Makes room for a pack of `len` bytes and returns where to write it.
#[no_mangle]
pub extern "C" fn vcs_pack_reserve(len: u32) -> u32 {
    reserve(&PACK, len)
}

/// Makes room for a request of `len` bytes and returns where to write it.
#[no_mangle]
pub extern "C" fn vcs_request_reserve(len: u32) -> u32 {
    reserve(&REQUEST, len)
}

/// Where the last reply starts.
#[no_mangle]
pub extern "C" fn vcs_out_ptr() -> u32 {
    OUT.lock().map_or(0, |b| b.as_ptr() as u32)
}

/// The last reply's length.
#[no_mangle]
pub extern "C" fn vcs_out_len() -> u32 {
    OUT.lock()
        .map_or(0, |b| u32::try_from(b.len()).unwrap_or(0))
}

fn answer(r: Reply) -> u32 {
    let (json, bytes, ok) = match r {
        Ok((j, b)) => (j, b, 1),
        Err(refusal) => (
            serde_json::json!({ "refusal": refusal.to_string() }),
            Vec::new(),
            0,
        ),
    };
    let text = json.to_string();
    if let Ok(mut out) = OUT.lock() {
        let mut v = Vec::with_capacity(LEN_BYTES + text.len() + bytes.len());
        v.extend_from_slice(&u32::try_from(text.len()).unwrap_or(0).to_le_bytes());
        v.extend_from_slice(text.as_bytes());
        v.extend_from_slice(&bytes);
        *out = v;
    }
    ok
}

/// The request's JSON and the bytes after it.
fn request() -> Reply {
    let req = REQUEST
        .lock()
        .map(|mut r| std::mem::take(&mut *r))
        .map_err(refuse)?;
    let head = req
        .get(..LEN_BYTES)
        .ok_or_else(|| refuse("request is truncated"))?;
    let mut lb = [0u8; LEN_BYTES];
    lb.copy_from_slice(head);
    let end = LEN_BYTES + u32::from_le_bytes(lb) as usize;
    let json = serde_json::from_slice(
        req.get(LEN_BYTES..end)
            .ok_or_else(|| refuse("request is truncated"))?,
    )
    .map_err(|e| refuse(format!("request JSON: {e}")))?;
    Ok((json, req[end..].to_vec()))
}

fn text(r: &serde_json::Value, k: &str) -> Result<String, StitchCustodyError> {
    r.get(k)
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .ok_or_else(|| refuse(format!("request names no {k}")))
}

fn with_open<T>(
    f: impl FnOnce(&mut OpenHistory) -> Result<T, StitchCustodyError>,
) -> Result<T, StitchCustodyError> {
    let mut g = OPEN.lock().map_err(refuse)?;
    f(g.as_mut().ok_or_else(|| refuse("no history is open"))?)
}

/// Opens the pack the module holds (which it gives up) with the request's `refs` and `head`,
/// checking every object and every ref's closure. Replies `{closure, capsuleKappa}`.
#[no_mangle]
pub extern "C" fn vcs_open() -> u32 {
    answer((|| {
        let (r, _) = request()?;
        let pack = PACK
            .lock()
            .map(|mut p| std::mem::take(&mut *p))
            .map_err(refuse)?;
        let refs = r
            .get("refs")
            .and_then(|v| v.as_object())
            .ok_or_else(|| refuse("request names no refs"))?
            .iter()
            .map(|(name, id)| format!("{} {name}\n", id.as_str().unwrap_or_default()))
            .collect::<String>();
        let (history, _) =
            VerdantGitHistory::import(pack, &refs, &text(&r, "head")?).map_err(refuse)?;
        let open = OpenHistory::open(history).map_err(refuse)?;
        let closure = serde_json::to_value(open.closure()).map_err(refuse)?;
        let capsule_kappa = open.capsule_kappa().map_err(refuse)?;
        *OPEN.lock().map_err(refuse)? = Some(open);
        Ok((
            serde_json::json!({ "closure": closure, "capsuleKappa": capsule_kappa }),
            Vec::new(),
        ))
    })())
}

/// Reads `path` at `commit`: replies `{mode}` and the file's bytes, or `{missing: true}`.
#[no_mangle]
pub extern "C" fn vcs_read() -> u32 {
    answer((|| {
        let (r, _) = request()?;
        with_open(|o| {
            Ok(
                match o
                    .read(&text(&r, "commit")?, &text(&r, "path")?)
                    .map_err(refuse)?
                {
                    Some((mode, bytes)) => (serde_json::json!({ "mode": mode }), bytes),
                    None => (serde_json::json!({ "missing": true }), Vec::new()),
                },
            )
        })
    })())
}

/// Lists the file paths at `commit` under `prefix`: replies `{paths}`.
#[no_mangle]
pub extern "C" fn vcs_list() -> u32 {
    answer((|| {
        let (r, _) = request()?;
        with_open(|o| {
            let paths = o
                .list(&text(&r, "commit")?, &text(&r, "prefix")?)
                .map_err(refuse)?;
            Ok((serde_json::json!({ "paths": paths }), Vec::new()))
        })
    })())
}

/// The changes from commit `from` to commit `to` as `git diff` reports them (VE-90): replies
/// `{paths}`, each with its statuses, modes, blob ids, rename similarity and hunks.
#[no_mangle]
pub extern "C" fn vcs_diff() -> u32 {
    answer((|| {
        let (r, _) = request()?;
        with_open(|o| {
            let paths = o
                .diff(&text(&r, "from")?, &text(&r, "to")?)
                .map_err(refuse)?;
            let paths = serde_json::to_value(paths).map_err(refuse)?;
            Ok((serde_json::json!({ "paths": paths }), Vec::new()))
        })
    })())
}

/// Commits the request's `changes` (`[{path, len}]`, `len` null for a removal; the puts' bytes
/// follow the JSON in order) on `branch` with `message`, `identity` and `seconds`, appending to the
/// open pack. With `from`, `branch` is a new branch created at the head of `from` (`VE-95`). Replies `{commit, refs, closure, capsuleKappa, capsuleByteLen}`.
#[no_mangle]
pub extern "C" fn vcs_commit() -> u32 {
    answer((|| {
        let (r, files) = request()?;
        let mut rest = files.as_slice();
        let mut changes: Vec<GitFileChange> = Vec::new();
        for c in r
            .get("changes")
            .and_then(|v| v.as_array())
            .ok_or_else(|| refuse("request names no changes"))?
        {
            let path = c
                .get("path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| refuse("a change names no path"))?;
            let bytes = match c.get("len").and_then(serde_json::Value::as_u64) {
                Some(n) => {
                    let n = usize::try_from(n).map_err(|_| refuse("a put is too large"))?;
                    let (b, tail) = rest
                        .split_at_checked(n)
                        .ok_or_else(|| refuse("a put is longer than the request"))?;
                    rest = tail;
                    Some(b.to_vec())
                }
                None => None,
            };
            changes.push((path.to_string(), bytes));
        }
        let seconds = r
            .get("seconds")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| refuse("request names no seconds"))?;
        let from = r.get("from").and_then(serde_json::Value::as_str);
        with_open(|o| {
            let commit = o
                .commit_from(
                    &text(&r, "branch")?,
                    from,
                    &changes,
                    &text(&r, "message")?,
                    &text(&r, "identity")?,
                    seconds,
                )
                .map_err(refuse)?;
            let json = serde_json::json!({
                "commit": commit,
                "refs": o.history().refs,
                "closure": serde_json::to_value(o.closure()).map_err(refuse)?,
                "capsuleKappa": o.capsule_kappa().map_err(refuse)?,
                "capsuleByteLen": o.capsule_len().map_err(refuse)?,
            });
            Ok((json, Vec::new()))
        })
    })())
}

/// Shard `index` of the open history's capsule in a `k`-of-`n` code: replies `{index}` and the
/// shard's STCH2 bytes.
#[no_mangle]
pub extern "C" fn vcs_shard(k: u32, n: u32, index: u32) -> u32 {
    answer((|| {
        let byte =
            |v: u32| u8::try_from(v).map_err(|_| refuse(format!("{v} is not a shard count")));
        let (k, n, index) = (byte(k)?, byte(n)?, byte(index)?);
        with_open(|o| {
            let s = o.shard(k, n, index).map_err(refuse)?;
            Ok((serde_json::json!({ "index": index }), s.to_binary_stch2()))
        })
    })())
}
