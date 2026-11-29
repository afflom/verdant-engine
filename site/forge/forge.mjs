// The Verdant forge (VE-89): commits to a Verdant-hosted Git history inside the browser.
//
// A history this origin holds (its pin and data shards in OPFS, kept by the kernel page, VE-83) is
// opened in the engine's own commit code compiled to WebAssembly (verdant-vcs.wasm, VE-87), which
// re-hashes every object. A write runs the caller's gates against the new tree first and commits
// nothing if one fails; then it commits on the branch, writes the new capsule's every shard and
// its pin into OPFS beside the old one, and asks the caller to sign the new pin (VE-88). Nothing
// leaves the browser: peers take the new pin and shards from this origin's custody.
import { createKernelStore, parseKernelPin } from "../stitch-kernel.mjs";

const te = new TextEncoder();
const td = new TextDecoder();
const STCH2_HEADER = 80;
const MAGIC_BYTES = 16;
const LEN_BYTES = 8;

export async function loadForgeWasm(source = new URL("./verdant-vcs.wasm", import.meta.url)) {
  const bytes = source instanceof Uint8Array ? source : new Uint8Array(await (await fetch(source)).arrayBuffer());
  const { instance } = await WebAssembly.instantiate(bytes, {});
  return instance.exports;
}

export function createForge({ wasm, store = createKernelStore() }) {
  let open = null;

  const mem = (ptr, len) => new Uint8Array(wasm.memory.buffer, ptr, len);
  function call(name, json, bytes = [], args = []) {
    const head = te.encode(JSON.stringify(json));
    const total = 4 + head.length + bytes.reduce((n, b) => n + b.length, 0);
    const view = mem(wasm.vcs_request_reserve(total), total);
    new DataView(view.buffer, view.byteOffset, 4).setUint32(0, head.length, true);
    view.set(head, 4);
    let at = 4 + head.length;
    for (const b of bytes) {
      view.set(b, at);
      at += b.length;
    }
    const ok = wasm[name](...args);
    const out = mem(wasm.vcs_out_ptr(), wasm.vcs_out_len());
    const jlen = new DataView(out.buffer, out.byteOffset, 4).getUint32(0, true);
    const reply = JSON.parse(td.decode(out.subarray(4, 4 + jlen)));
    if (!ok) throw new Error(`Refused: ${reply.refusal}`);
    return { reply, bytes: out.slice(4 + jlen) };
  }

  async function pinOf(capsuleKappa) {
    const raw = await store.read(capsuleKappa, "pin.json");
    if (!raw) throw new Error(`This browser holds no pin for capsule ${capsuleKappa}`);
    return parseKernelPin(td.decode(raw));
  }

  // Moves the history's pack straight from its data shards into the module, then opens it there.
  async function openHistory(capsuleKappa) {
    if (open?.pin.capsuleKappa === capsuleKappa) return open;
    const pin = await pinOf(capsuleKappa);
    const shardLen = Math.ceil(pin.capsuleByteLen / pin.dataShardsK);
    const shards = [];
    for (let i = 0; i < pin.dataShardsK; i++) {
      const raw = await store.read(capsuleKappa, `shard-${i}.stch`);
      if (!raw) throw new Error(`Data shard ${i} of ${pin.name} is not held here; fetch it from a peer on the kernel page first`);
      shards.push(raw);
    }
    const at = (offset, len) => {
      const out = new Uint8Array(len);
      for (let got = 0; got < len; ) {
        const s = Math.floor((offset + got) / shardLen);
        const o = (offset + got) % shardLen;
        const n = Math.min(len - got, shardLen - o);
        out.set(shards[s].subarray(STCH2_HEADER + o, STCH2_HEADER + o + n), got);
        got += n;
      }
      return out;
    };
    if (td.decode(at(0, MAGIC_BYTES)) !== "VDNT_GIT_HIST_V1") throw new Error(`${pin.name} is not a Verdant Git history capsule`);
    const metaLen = Number(new DataView(at(MAGIC_BYTES, LEN_BYTES).buffer).getBigUint64(0));
    const packStart = MAGIC_BYTES + LEN_BYTES + metaLen;
    const packLen = pin.capsuleByteLen - packStart;
    const dst = mem(wasm.vcs_pack_reserve(packLen), packLen);
    for (let got = 0; got < packLen; ) {
      const offset = packStart + got;
      const s = Math.floor(offset / shardLen);
      const o = offset % shardLen;
      const n = Math.min(packLen - got, shardLen - o);
      dst.set(shards[s].subarray(STCH2_HEADER + o, STCH2_HEADER + o + n), got);
      got += n;
    }
    shards.length = 0;
    const { reply } = call("vcs_open", { refs: pin.refs, head: pin.head });
    if (reply.capsuleKappa !== pin.capsuleKappa) throw new Error(`The held shards rebuild capsule ${reply.capsuleKappa}, not the pinned ${pin.capsuleKappa}`);
    open = { pin, closure: reply.closure };
    return open;
  }

  function read(commit, path) {
    const { reply, bytes } = call("vcs_read", { commit, path });
    return reply.missing ? null : bytes;
  }
  const list = (commit, prefix = "") => call("vcs_list", { commit, prefix }).reply.paths;

  // The new tree as the gates see it: the parent's files, with the puts and removals applied.
  function treeView(parent, puts, deletes) {
    const put = new Map(puts.map((p) => [p.path, p.bytes]));
    const gone = new Set(deletes);
    return {
      read: (path) => (put.has(path) ? put.get(path) : gone.has(path) ? null : read(parent, path)),
      list(prefix = "") {
        const inside = (p) => !prefix || p === prefix || p.startsWith(`${prefix.replace(/\/+$/, "")}/`);
        const paths = new Set(list(parent, prefix).filter((p) => !gone.has(p)));
        for (const p of put.keys()) if (inside(p)) paths.add(p);
        return [...paths].sort();
      },
    };
  }

  // With `from`, `branch` is a new branch created at the head of the branch `from` names, as
  // `git branch <branch> <from>` does (VE-95); without it, `branch` must already exist.
  async function write({ capsuleKappa, branch = "refs/heads/main", from = null, puts = [], deletes = [], message, author, time = Math.floor(Date.now() / 1000), gates = [], sign = null }) {
    const { pin } = await openHistory(capsuleKappa);
    if (from !== null && pin.refs[branch]) throw new Error(`${pin.name} already has ${branch}; name from only to create a branch`);
    const parent = pin.refs[from ?? branch];
    if (!parent) throw new Error(`${pin.name} has no branch ${from ?? branch}`);
    const files = puts.map((p) => ({ path: p.path, bytes: typeof p.bytes === "string" ? te.encode(p.bytes) : new Uint8Array(p.bytes) }));
    const tree = treeView(parent, files, deletes);
    const results = [];
    for (const gate of gates) {
      let r;
      try {
        r = await gate(tree);
      } catch (err) {
        r = { name: gate.name || "gate", passed: false, report: String(err?.message || err) };
      }
      results.push(r);
      if (!r?.passed) return { ok: false, gates: results };
    }
    const changes = [...files.map((f) => ({ path: f.path, len: f.bytes.length })), ...deletes.map((path) => ({ path, len: null }))];
    const { reply } = call("vcs_commit", { branch, ...(from === null ? {} : { from }), message, identity: author, seconds: time, changes }, files.map((f) => f.bytes));
    const next = { ...pin, capsuleKappa: reply.capsuleKappa, capsuleByteLen: reply.capsuleByteLen, refs: reply.refs, closure: reply.closure };
    for (let i = 0; i < pin.totalShardsN; i++) {
      const { bytes } = call("vcs_shard", {}, [], [pin.dataShardsK, pin.totalShardsN, i]);
      await store.write(next.capsuleKappa, `shard-${i}.stch`, bytes);
    }
    await store.write(next.capsuleKappa, "pin.json", te.encode(JSON.stringify(next)));
    open = { pin: next, closure: reply.closure };
    const signature = sign ? await sign(next, pin.capsuleKappa) : null;
    return { ok: true, pin: next, commit: reply.commit, parentCapsuleKappa: pin.capsuleKappa, gates: results, signature };
  }

  // The head of `branch` as a gate sees a tree: read(path) gives bytes or null, list(prefix) every
  // file path under prefix (all of them for ""), recursive, relative to the root, sorted.
  async function tree(capsuleKappa, branch = "refs/heads/main") {
    const { pin } = await openHistory(capsuleKappa);
    const commit = pin.refs[branch];
    if (!commit) throw new Error(`${pin.name} has no branch ${branch}`);
    return { commit, read: (path) => read(commit, path), list: (prefix = "") => list(commit, prefix) };
  }

  // The changes between two commits or branches of a held history, as `git diff <from> <to>` gives
  // them on its mirror (VE-90): [{path, oldPath, oldMode, newMode, oldBlob, newBlob, status,
  // similarity?, binary, hunks: [{oldStart, oldCount, newStart, newCount, section?, lines}]}].
  async function diff(capsuleKappa, from, to) {
    const { pin } = await openHistory(capsuleKappa);
    const commit = (name) => pin.refs[name] ?? name;
    return call("vcs_diff", { from: commit(from), to: commit(to) }).reply.paths;
  }

  // The refs of a held history at `capsuleKappa`, as its pin names them.
  async function refs(capsuleKappa) {
    return { ...(await pinOf(capsuleKappa)).refs };
  }

  return { open: openHistory, read, list, tree, write, diff, refs };
}
