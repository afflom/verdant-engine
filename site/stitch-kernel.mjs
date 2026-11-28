// Verdant Engine — kernel shard custody in the browser (VE-83).
//
// A browser that holds kernel shards is a Verdant host: shards are pinned to Verdant, never to one gateway.
// This module (1) imports pinned Git-history shards (`verdant/git-history-pin/2`, VE-82) that a person drops
// in as files, (2) keeps each one in the origin's private file system (WHATWG File System, OPFS) only after
// its STCH2 header, payload SHA-256 and capsule kappa match the pin, and (3) serves and fetches shards over
// a WebRTC data channel (RFC 8831), in messages of at most 16 KiB, the size RFC 8831 section 6.6 says
// every implementation interoperates at. Lazy-loaded; nothing runs until a person asks.

import { verifyStch2Shard, createResourceAdmissionLedger } from "./stitch-swarm.mjs";

export const KERNEL_PIN_SPEC = "verdant/git-history-pin/2";
export const KERNEL_CHANNEL_LABEL = "verdant-kernel-v1";
export const KERNEL_CHUNK_BYTES = 16 * 1024;
const KERNEL_SEND_HIGH_BYTES = 1024 * 1024;
const KERNEL_SEND_LOW_BYTES = 256 * 1024;
const KERNEL_IDLE_MS = 60 * 1000;
const OPFS_ROOT = "verdant-kernel-v1";
const HEX64 = /^[0-9a-f]{64}$/;

const te = new TextEncoder();

function toHex(u8) {
  let out = "";
  for (let i = 0; i < u8.length; i++) out += u8[i].toString(16).padStart(2, "0");
  return out;
}

// A `verdant/git-history-pin/2` document, checked: named stitch://verdant/<name>.
export function parseKernelPin(text) {
  const pin = typeof text === "string" ? JSON.parse(text) : text;
  if (pin?.spec !== KERNEL_PIN_SPEC) throw new Error(`Not a ${KERNEL_PIN_SPEC} document`);
  const kappa = String(pin.capsuleKappa || "").toLowerCase();
  if (!/^stitch:\/\/verdant\/[a-z0-9][a-z0-9-]*(\/[a-z0-9][a-z0-9-]*)*$/.test(String(pin.name))) throw new Error("Pin name must be stitch://verdant/<name>");
  if (!HEX64.test(kappa)) throw new Error("Pin capsuleKappa must be a 64-character SHA-256 hex digest");
  const k = Number(pin.dataShardsK);
  const n = Number(pin.totalShardsN);
  if (!Number.isInteger(k) || !Number.isInteger(n) || k < 1 || n < k) throw new Error(`Invalid pin geometry k=${k} n=${n}`);
  if (!Number.isInteger(pin.capsuleByteLen) || pin.capsuleByteLen < 1 || pin.capsuleByteLen >= 2 ** 32) {
    throw new Error("Invalid pin capsuleByteLen (STCH2 holds lengths below 2^32)");
  }
  return { ...pin, capsuleKappa: kappa, dataShardsK: k, totalShardsN: n };
}

// One shard against its pin: STCH2 header, payload SHA-256, capsule kappa, geometry and exact length.
export async function verifyKernelShard(pin, rawBytes) {
  const shard = await verifyStch2Shard(rawBytes, pin.capsuleKappa);
  if (shard.k !== pin.dataShardsK || shard.n !== pin.totalShardsN) {
    throw new Error(`Shard ${shard.index} geometry ${shard.k}-of-${shard.n} differs from the pin`);
  }
  if (shard.rawBytes.byteLength !== kernelShardByteLen(pin)) {
    throw new Error(`Shard ${shard.index} is ${shard.rawBytes.byteLength} bytes, the pin's shards are ${kernelShardByteLen(pin)}`);
  }
  if (shard.originalByteLen !== pin.capsuleByteLen) {
    throw new Error(`Shard ${shard.index} capsule length differs from the pin`);
  }
  return shard;
}

// Rebuilds the capsule from data shards 0..k-1 (the code is systematic) and checks its pinned SHA-256.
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

// OPFS store: <root>/<capsuleKappa>/pin.json and shard-<i>.stch; an in-memory map stands in without OPFS.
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

// One browser's custody: imports dropped files, keeps what verifies, reloads it when reopened, answers peers.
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
    emit("pin-added", { name: pin.name, capsuleKappa: pin.capsuleKappa });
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
    emit("shard-held", { name: pin.name, index: shard.index, bytes: u8.byteLength });
    return { capsuleKappa: kappa, index: shard.index };
  }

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
      results.push({ name: pin.name, capsuleKappa: kappa, held: [...held.get(kappa).keys()].sort((a, b) => a - b), capsule });
    }
    emit("imported", { results, refused });
    return { results, refused };
  }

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
      name: pin.name,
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

// Every STCH2 shard of a pin is the 80-byte header plus ceil(capsuleByteLen / k).
export function kernelShardByteLen(pin) {
  return 80 + Math.ceil(pin.capsuleByteLen / pin.dataShardsK);
}

// The kernel protocol on one RTCDataChannel: JSON `have` / `want` / `shard` / `refuse`, then shard bytes in
// <= 16 KiB binary messages. Sends wait on `bufferedamountlow`; a received shard must be the one asked for.
export function attachKernelChannel(channel, custody, { peerPrismId = "", onEvent = null, idleMs = KERNEL_IDLE_MS, listen = true } = {}) {
  channel.binaryType = "arraybuffer";
  channel.bufferedAmountLowThreshold = KERNEL_SEND_LOW_BYTES;
  const emit = (kind, detail) => {
    try { onEvent?.({ kind, detail, ts: Date.now() }); } catch {}
  };
  const waiting = new Map();
  let incoming = null;
  let remoteInventory = [];
  let sending = Promise.resolve();

  const sendJson = (obj) => channel.send(JSON.stringify(obj));
  const drained = () =>
    (channel.bufferedAmount ?? 0) <= KERNEL_SEND_HIGH_BYTES
      ? Promise.resolve()
      : new Promise((resolve) => channel.addEventListener("bufferedamountlow", resolve, { once: true }));

  async function serve(kappa, index) {
    try {
      const raw = custody.shardBytes(kappa, index);
      if (!raw) throw new Error("not held");
      custody.budget.reserve({ requests: 1, transferBytes: raw.byteLength, computeSteps: 1 });
      sendJson({ t: "shard", capsuleKappa: kappa, index, bytes: raw.byteLength });
      for (let at = 0; at < raw.byteLength; at += KERNEL_CHUNK_BYTES) {
        await drained();
        channel.send(raw.subarray(at, Math.min(at + KERNEL_CHUNK_BYTES, raw.byteLength)));
      }
      emit("shard-served", { peerPrismId, capsuleKappa: kappa, index, bytes: raw.byteLength });
    } catch (err) {
      try { sendJson({ t: "refuse", capsuleKappa: kappa, index, reason: String(err?.message || err) }); } catch {}
    }
  }

  function settle(key, err, value) {
    const w = waiting.get(key);
    if (!w) return;
    waiting.delete(key);
    clearTimeout(w.timer);
    if (err) w.reject(err);
    else w.resolve(value);
  }

  function touch(key) {
    const w = waiting.get(key);
    if (!w) return;
    clearTimeout(w.timer);
    w.timer = setTimeout(() => {
      if (incoming && `${incoming.capsuleKappa}/${incoming.index}` === key) incoming = null;
      settle(key, new Error(`Peer sent nothing for ${idleMs} ms`));
    }, idleMs);
  }

  async function finishIncoming() {
    const done = incoming;
    incoming = null;
    const key = `${done.capsuleKappa}/${done.index}`;
    try {
      if (toHex(done.buf.subarray(16, 48)) !== done.capsuleKappa || done.buf[10] !== done.index) {
        throw new Error(`Peer sent a different shard than ${key}`);
      }
      settle(key, null, await custody.addShard(done.buf));
    } catch (err) {
      settle(key, err);
    }
  }

  function receive(data) {
    if (typeof data === "string") {
      let msg;
      try { msg = JSON.parse(data); } catch { return; }
      const key = `${msg.capsuleKappa}/${msg.index}`;
      if (msg.t === "have" && Array.isArray(msg.inventory)) {
        remoteInventory = msg.inventory;
        emit("peer-inventory", { peerPrismId, inventory: remoteInventory });
      } else if (msg.t === "want" && HEX64.test(String(msg.capsuleKappa)) && Number.isInteger(msg.index)) {
        sending = sending.then(() => serve(msg.capsuleKappa, msg.index));
      } else if (msg.t === "shard" && waiting.has(key) && !incoming) {
        const pin = custody.pinOf(msg.capsuleKappa);
        if (msg.bytes !== kernelShardByteLen(pin)) {
          settle(key, new Error(`Peer announced ${msg.bytes} bytes, the pin's shards are ${kernelShardByteLen(pin)}`));
          return;
        }
        incoming = { capsuleKappa: msg.capsuleKappa, index: msg.index, buf: new Uint8Array(msg.bytes), at: 0 };
        touch(key);
      } else if (msg.t === "refuse") {
        settle(key, new Error(`Peer refused shard ${msg.index}: ${msg.reason}`));
      }
      return;
    }
    if (!incoming) return;
    const key = `${incoming.capsuleKappa}/${incoming.index}`;
    const chunk = new Uint8Array(data);
    if (incoming.at + chunk.byteLength > incoming.buf.byteLength) {
      incoming = null;
      settle(key, new Error("Peer sent more bytes than it announced"));
      return;
    }
    incoming.buf.set(chunk, incoming.at);
    incoming.at += chunk.byteLength;
    touch(key);
    if (incoming.at === incoming.buf.byteLength) finishIncoming();
  }

  if (listen) channel.addEventListener("message", ({ data }) => receive(data));

  function announce() {
    sendJson({ t: "have", inventory: custody.inventory() });
  }

  function want(capsuleKappa, index) {
    if (!custody.pinOf(capsuleKappa)) return Promise.reject(new Error(`No pin held for capsule ${capsuleKappa}`));
    const key = `${capsuleKappa}/${index}`;
    if (waiting.has(key)) return Promise.reject(new Error(`Already waiting for ${key}`));
    return new Promise((resolve, reject) => {
      waiting.set(key, { resolve, reject, timer: null });
      touch(key);
      sendJson({ t: "want", capsuleKappa, index });
    });
  }

  // Fetches the data shards 0..k-1 this browser lacks (they are what rebuild the capsule here).
  async function fillFromPeer() {
    const got = [];
    for (const entry of remoteInventory) {
      const pin = custody.pinOf(entry.capsuleKappa);
      if (!pin || !Array.isArray(entry.held)) continue;
      const theirs = new Set(entry.held);
      const mine = new Set(custody.inventory().find((e) => e.capsuleKappa === pin.capsuleKappa)?.held ?? []);
      for (let index = 0; index < pin.dataShardsK; index++) {
        if (mine.has(index) || !theirs.has(index)) continue;
        got.push(await want(pin.capsuleKappa, index));
      }
    }
    return got;
  }

  return { announce, want, fillFromPeer, receive, remoteInventory: () => remoteInventory };
}
