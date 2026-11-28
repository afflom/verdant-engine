// Verdant Engine — kernel shard custody in the browser (VE-83).
//
// A browser that holds kernel shards is a Verdant host: shards are pinned to Verdant, never to one gateway.
// This module (1) imports pinned Git-history shards (`verdant/git-history-pin/1`, VE-82) that a person drops
// in as files, (2) keeps each one in the origin's private file system (WHATWG File System, OPFS) only after
// its STCH2 header, payload SHA-256 and capsule kappa match the pin, and (3) serves and fetches shards over
// a WebRTC data channel (RFC 8831), in messages of at most 16 KiB, the size RFC 8831 section 6.6 says
// every implementation interoperates at. Lazy-loaded; nothing runs until a person asks.

import { verifyStch2Shard, createResourceAdmissionLedger } from "./stitch-swarm.mjs";

export const KERNEL_PIN_SPEC = "verdant/git-history-pin/1";
export const KERNEL_CHANNEL_LABEL = "verdant-kernel-v1";
export const KERNEL_CHUNK_BYTES = 16 * 1024;
const OPFS_ROOT = "verdant-kernel-v1";
const HEX64 = /^[0-9a-f]{64}$/;

const te = new TextEncoder();

function toHex(u8) {
  let out = "";
  for (let i = 0; i < u8.length; i++) out += u8[i].toString(16).padStart(2, "0");
  return out;
}

/** Parses and checks a `verdant/git-history-pin/1` document. */
export function parseKernelPin(text) {
  const pin = typeof text === "string" ? JSON.parse(text) : text;
  if (pin?.spec !== KERNEL_PIN_SPEC) throw new Error(`Not a ${KERNEL_PIN_SPEC} document`);
  const kappa = String(pin.capsuleKappa || "").toLowerCase();
  if (!HEX64.test(kappa)) throw new Error("Pin capsuleKappa must be a 64-character SHA-256 hex digest");
  const k = Number(pin.dataShardsK);
  const n = Number(pin.totalShardsN);
  if (!Number.isInteger(k) || !Number.isInteger(n) || k < 1 || n < k) throw new Error(`Invalid pin geometry k=${k} n=${n}`);
  if (!Number.isInteger(pin.capsuleByteLen) || pin.capsuleByteLen < 1) throw new Error("Invalid pin capsuleByteLen");
  return { ...pin, capsuleKappa: kappa, dataShardsK: k, totalShardsN: n };
}

/** Checks one shard against its pin: STCH2 header, payload SHA-256, capsule kappa, geometry and length. */
export async function verifyKernelShard(pin, rawBytes) {
  const shard = await verifyStch2Shard(rawBytes, pin.capsuleKappa);
  if (shard.k !== pin.dataShardsK || shard.n !== pin.totalShardsN) {
    throw new Error(`Shard ${shard.index} geometry ${shard.k}-of-${shard.n} differs from the pin`);
  }
  if (shard.originalByteLen !== pin.capsuleByteLen % 2 ** 32) {
    throw new Error(`Shard ${shard.index} capsule length differs from the pin`);
  }
  return shard;
}

/**
 * Rebuilds the capsule from data shards 0..k-1 (the code is systematic) and checks its SHA-256 against the pin.
 * This is the end-to-end proof that the held shards are the pinned history, not only well-formed shards.
 */
export async function verifyCapsuleFromDataShards(pin, shardsByIndex) {
  const parts = [];
  for (let i = 0; i < pin.dataShardsK; i++) {
    const raw = shardsByIndex.get(i);
    if (!raw) return { checked: false, reason: `data shard ${i} not held` };
    parts.push(raw.subarray(80));
  }
  const capsule = new Uint8Array(pin.capsuleByteLen);
  let at = 0;
  for (const p of parts) {
    const take = Math.min(p.byteLength, capsule.byteLength - at);
    capsule.set(p.subarray(0, take), at);
    at += take;
    if (at === capsule.byteLength) break;
  }
  if (at !== capsule.byteLength) return { checked: false, reason: "data shards shorter than the capsule" };
  const digest = toHex(new Uint8Array(await globalThis.crypto.subtle.digest("SHA-256", capsule)));
  if (digest !== pin.capsuleKappa) throw new Error(`Capsule SHA-256 ${digest} is not the pinned ${pin.capsuleKappa}`);
  return { checked: true, capsuleKappa: digest };
}

/** OPFS-backed store: `<root>/<capsuleKappa>/pin.json` and `shard-<i>.stch`. An in-memory map stands in without OPFS. */
export function createKernelStore({ storage = globalThis.navigator?.storage } = {}) {
  const memory = new Map();
  async function dirFor(kappa, create) {
    if (!storage?.getDirectory) return null;
    const root = await storage.getDirectory();
    const top = await root.getDirectoryHandle(OPFS_ROOT, { create });
    return top.getDirectoryHandle(kappa, { create });
  }
  async function write(kappa, name, bytes) {
    const dir = await dirFor(kappa, true);
    if (!dir) {
      memory.set(`${kappa}/${name}`, bytes);
      return;
    }
    const fh = await dir.getFileHandle(name, { create: true });
    const w = await fh.createWritable();
    await w.write(bytes);
    await w.close();
  }
  async function read(kappa, name) {
    const dir = await dirFor(kappa, false).catch(() => null);
    if (!dir) return memory.get(`${kappa}/${name}`) ?? null;
    try {
      const fh = await dir.getFileHandle(name);
      return new Uint8Array(await (await fh.getFile()).arrayBuffer());
    } catch {
      return null;
    }
  }
  /** Every kept capsule: its kappa and the file names under it. */
  async function list() {
    if (!storage?.getDirectory) {
      const out = new Map();
      for (const key of memory.keys()) {
        const [kappa, name] = key.split("/");
        out.set(kappa, [...(out.get(kappa) ?? []), name]);
      }
      return [...out].map(([kappa, names]) => ({ kappa, names }));
    }
    const root = await storage.getDirectory();
    const top = await root.getDirectoryHandle(OPFS_ROOT, { create: true });
    const out = [];
    for await (const [kappa, handle] of top.entries()) {
      if (handle.kind !== "directory" || !HEX64.test(kappa)) continue;
      const names = [];
      for await (const [name] of handle.entries()) names.push(name);
      out.push({ kappa, names });
    }
    return out;
  }
  return { write, read, list };
}

/**
 * Kernel custody for one browser: imports dropped files, keeps what verifies, and answers peers.
 * `budgetOverrides` is the storage and transfer the person consented to (`StitchBudgetLedger` owner pool).
 */
export function createKernelCustody({ store = createKernelStore(), budgetOverrides = {}, onEvent = null } = {}) {
  const pins = new Map();
  const held = new Map();
  const budget = createResourceAdmissionLedger(budgetOverrides);
  const emit = (kind, detail) => {
    try { onEvent?.({ kind, detail, ts: Date.now() }); } catch {}
  };

  async function addPin(pinText) {
    const pin = parseKernelPin(pinText);
    pins.set(pin.capsuleKappa, pin);
    if (!held.has(pin.capsuleKappa)) held.set(pin.capsuleKappa, new Map());
    await store.write(pin.capsuleKappa, "pin.json", te.encode(JSON.stringify(pin)));
    emit("pin-added", { repository: pin.repository, capsuleKappa: pin.capsuleKappa });
    return pin;
  }

  async function addShard(rawBytes) {
    const u8 = rawBytes instanceof Uint8Array ? rawBytes : new Uint8Array(rawBytes);
    const kappa = toHex(u8.subarray(16, 48));
    const pin = pins.get(kappa);
    if (!pin) throw new Error(`No pin held for capsule ${kappa}`);
    const shard = await verifyKernelShard(pin, u8);
    budget.reserve({ requests: 1, storageBytes: u8.byteLength, computeSteps: 1 });
    held.get(kappa).set(shard.index, u8);
    await store.write(kappa, `shard-${shard.index}.stch`, u8);
    emit("shard-held", { repository: pin.repository, index: shard.index, bytes: u8.byteLength });
    return { capsuleKappa: kappa, index: shard.index };
  }

  /** Imports dropped files: every `*.json` pin first, then every `*.stch` shard. Returns per-repository results. */
  async function importFiles(files) {
    const list = [...files];
    for (const f of list.filter((f) => f.name.endsWith(".json"))) await addPin(await f.text());
    const refused = [];
    for (const f of list.filter((f) => f.name.endsWith(".stch"))) {
      try {
        await addShard(new Uint8Array(await f.arrayBuffer()));
      } catch (err) {
        refused.push({ file: f.name, reason: String(err?.message || err) });
      }
    }
    const results = [];
    for (const [kappa, pin] of pins) {
      const capsule = await verifyCapsuleFromDataShards(pin, held.get(kappa));
      results.push({ repository: pin.repository, capsuleKappa: kappa, held: [...held.get(kappa).keys()].sort((a, b) => a - b), capsule });
    }
    emit("imported", { results, refused });
    return { results, refused };
  }

  /** Reloads what this origin kept, checking every shard again, so a reopened browser keeps seeding. */
  async function restore() {
    for (const { kappa, names } of await store.list()) {
      const pinBytes = await store.read(kappa, "pin.json");
      if (!pinBytes) continue;
      const pin = parseKernelPin(new TextDecoder().decode(pinBytes));
      if (pin.capsuleKappa !== kappa) continue;
      pins.set(kappa, pin);
      if (!held.has(kappa)) held.set(kappa, new Map());
      for (const name of names.filter((n) => /^shard-\d+\.stch$/.test(n))) {
        const raw = await store.read(kappa, name);
        try {
          const shard = await verifyKernelShard(pin, raw);
          budget.reserve({ requests: 1, storageBytes: raw.byteLength, computeSteps: 1 });
          held.get(kappa).set(shard.index, raw);
        } catch {}
      }
    }
    return inventory();
  }

  function inventory() {
    return [...pins.values()].map((pin) => ({
      repository: pin.repository,
      capsuleKappa: pin.capsuleKappa,
      held: [...held.get(pin.capsuleKappa).keys()].sort((a, b) => a - b),
    }));
  }

  function shardBytes(kappa, index) {
    return held.get(kappa)?.get(index) ?? null;
  }

  function pinOf(kappa) {
    return pins.get(kappa) ?? null;
  }

  return { addPin, addShard, importFiles, restore, inventory, shardBytes, pinOf, budget };
}

/**
 * The kernel protocol on one RTCDataChannel. Control messages are JSON strings; shard bytes follow as
 * binary messages of at most 16 KiB. Messages: `have` (inventory), `want` {capsuleKappa, index},
 * `shard` {capsuleKappa, index, bytes} followed by the chunks, `refuse` {capsuleKappa, index, reason}.
 * A received shard is kept only when it verifies against a pin this browser holds.
 */
export function attachKernelChannel(channel, custody, { peerPrismId = "", onEvent = null } = {}) {
  channel.binaryType = "arraybuffer";
  const emit = (kind, detail) => {
    try { onEvent?.({ kind, detail, ts: Date.now() }); } catch {}
  };
  const waiting = new Map();
  let incoming = null;
  let remoteInventory = [];

  const sendJson = (obj) => channel.send(JSON.stringify(obj));

  function serve(kappa, index) {
    const raw = custody.shardBytes(kappa, index);
    if (!raw) {
      sendJson({ t: "refuse", capsuleKappa: kappa, index, reason: "not held" });
      return;
    }
    custody.budget.reserve({ requests: 1, transferBytes: raw.byteLength, computeSteps: 1 });
    sendJson({ t: "shard", capsuleKappa: kappa, index, bytes: raw.byteLength });
    for (let at = 0; at < raw.byteLength; at += KERNEL_CHUNK_BYTES) {
      channel.send(raw.subarray(at, Math.min(at + KERNEL_CHUNK_BYTES, raw.byteLength)));
    }
    emit("shard-served", { peerPrismId, capsuleKappa: kappa, index, bytes: raw.byteLength });
  }

  async function finishIncoming() {
    const done = incoming;
    incoming = null;
    const key = `${done.capsuleKappa}/${done.index}`;
    const w = waiting.get(key);
    waiting.delete(key);
    try {
      const got = await custody.addShard(done.buf);
      w?.resolve(got);
    } catch (err) {
      w?.reject(err);
    }
  }

  channel.addEventListener("message", ({ data }) => {
    if (typeof data === "string") {
      let msg;
      try { msg = JSON.parse(data); } catch { return; }
      if (msg.t === "have" && Array.isArray(msg.inventory)) {
        remoteInventory = msg.inventory;
        emit("peer-inventory", { peerPrismId, inventory: remoteInventory });
      } else if (msg.t === "want" && HEX64.test(String(msg.capsuleKappa)) && Number.isInteger(msg.index)) {
        serve(msg.capsuleKappa, msg.index);
      } else if (msg.t === "shard" && waiting.has(`${msg.capsuleKappa}/${msg.index}`) && Number.isInteger(msg.bytes) && msg.bytes > 80) {
        incoming = { capsuleKappa: msg.capsuleKappa, index: msg.index, buf: new Uint8Array(msg.bytes), at: 0 };
      } else if (msg.t === "refuse") {
        const key = `${msg.capsuleKappa}/${msg.index}`;
        waiting.get(key)?.reject(new Error(`Peer refused shard ${msg.index}: ${msg.reason}`));
        waiting.delete(key);
      }
      return;
    }
    if (!incoming) return;
    const chunk = new Uint8Array(data);
    if (incoming.at + chunk.byteLength > incoming.buf.byteLength) {
      const key = `${incoming.capsuleKappa}/${incoming.index}`;
      waiting.get(key)?.reject(new Error("Peer sent more bytes than it announced"));
      waiting.delete(key);
      incoming = null;
      return;
    }
    incoming.buf.set(chunk, incoming.at);
    incoming.at += chunk.byteLength;
    if (incoming.at === incoming.buf.byteLength) finishIncoming();
  });

  function announce() {
    sendJson({ t: "have", inventory: custody.inventory() });
  }

  function want(capsuleKappa, index) {
    if (!custody.pinOf(capsuleKappa)) return Promise.reject(new Error(`No pin held for capsule ${capsuleKappa}`));
    return new Promise((resolve, reject) => {
      waiting.set(`${capsuleKappa}/${index}`, { resolve, reject });
      sendJson({ t: "want", capsuleKappa, index });
    });
  }

  /** Fetches, one at a time, every shard the peer has for a held pin that this browser lacks, up to k per capsule. */
  async function fillFromPeer() {
    const got = [];
    for (const entry of remoteInventory) {
      const pin = custody.pinOf(entry.capsuleKappa);
      if (!pin) continue;
      const mine = new Set(custody.inventory().find((e) => e.capsuleKappa === pin.capsuleKappa)?.held ?? []);
      for (const index of entry.held) {
        if (mine.size >= pin.dataShardsK) break;
        if (mine.has(index)) continue;
        got.push(await want(pin.capsuleKappa, index));
        mine.add(index);
      }
    }
    return got;
  }

  return { announce, want, fillFromPeer, remoteInventory: () => remoteInventory };
}

