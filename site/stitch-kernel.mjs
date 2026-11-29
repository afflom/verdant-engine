// Verdant Engine — kernel shard custody in the browser (VE-83).
//
// A browser that holds kernel shards is a Verdant host: shards are pinned to Verdant, never to one gateway.
// This module (1) imports pinned Git-history shards (`verdant/git-history-pin/2`, VE-82) that a person drops
// in as files, (2) keeps each one in the origin's private file system (WHATWG File System, OPFS) only after
// its STCH2 header, payload SHA-256 and capsule kappa match the pin, and (3) serves and fetches shards over
// a WebRTC data channel (RFC 8831), in messages of at most 16 KiB, the size RFC 8831 section 6.6 says
// every implementation interoperates at. Lazy-loaded; nothing runs until a person asks.

import { verifyStch2Shard, createResourceAdmissionLedger, toHex, sha256Hex } from "./stitch-swarm.mjs";

export const KERNEL_PIN_SPEC = "verdant/git-history-pin/2";
export const KERNEL_CHANNEL_LABEL = "verdant-kernel-v1";
export const KERNEL_CHUNK_BYTES = 16 * 1024;
const KERNEL_SEND_HIGH_BYTES = 1024 * 1024;
const KERNEL_SEND_LOW_BYTES = 256 * 1024;
const KERNEL_IDLE_MS = 60 * 1000;
const OPFS_ROOT = "verdant-kernel-v1";
const HEX64 = /^[0-9a-f]{64}$/;
const NAME = /^stitch:\/\/verdant\/[a-z0-9][a-z0-9-]*(\/[a-z0-9][a-z0-9-]*)*$/;
const SHARD_FILE = /^shard-\d+\.stch$/;

const errText = (err) => String(err?.message || err);
const emitter = (onEvent) => (kind, detail) => {
  try { onEvent?.({ kind, detail, ts: Date.now() }); } catch {}
};
const keyOf = (kappa, index) => `${kappa}/${index}`;
const sorted = (map) => [...map.keys()].sort((a, b) => a - b);

// A `verdant/git-history-pin/2` document, checked: named stitch://verdant/<name>.
export function parseKernelPin(text) {
  const pin = typeof text === "string" ? JSON.parse(text) : text;
  if (pin?.spec !== KERNEL_PIN_SPEC) throw new Error(`Not a ${KERNEL_PIN_SPEC} document`);
  const kappa = String(pin.capsuleKappa || "").toLowerCase();
  const k = Number(pin.dataShardsK);
  const n = Number(pin.totalShardsN);
  const len = pin.capsuleByteLen;
  if (!NAME.test(String(pin.name))) throw new Error("Pin name must be stitch://verdant/<name>");
  if (!HEX64.test(kappa)) throw new Error("Pin capsuleKappa must be a SHA-256 hex digest");
  if (!Number.isInteger(k) || !Number.isInteger(n) || k < 1 || n < k) throw new Error(`Invalid pin geometry k=${k} n=${n}`);
  if (!Number.isInteger(len) || len < 1 || len >= 2 ** 32) throw new Error("Pin capsuleByteLen must be below 2^32 (STCH2)");
  return { ...pin, capsuleKappa: kappa, dataShardsK: k, totalShardsN: n };
}

// Every STCH2 shard of a pin is the 80-byte header plus ceil(capsuleByteLen / k).
export function kernelShardByteLen(pin) {
  return 80 + Math.ceil(pin.capsuleByteLen / pin.dataShardsK);
}

// One shard against its pin: STCH2 header, payload SHA-256, capsule kappa, geometry and exact length.
export async function verifyKernelShard(pin, rawBytes) {
  const s = await verifyStch2Shard(rawBytes, pin.capsuleKappa);
  if (s.k !== pin.dataShardsK || s.n !== pin.totalShardsN || s.originalByteLen !== pin.capsuleByteLen || s.rawBytes.byteLength !== kernelShardByteLen(pin)) {
    throw new Error(`Shard ${s.index} geometry or length differs from the pin`);
  }
  return s;
}

// Rebuilds the capsule from data shards 0..k-1 (the code is systematic) and checks its pinned SHA-256.
export async function verifyCapsuleFromDataShards(pin, shardsByIndex) {
  const capsule = new Uint8Array(pin.capsuleByteLen);
  for (let i = 0, at = 0; at < capsule.byteLength; i++) {
    const raw = i < pin.dataShardsK ? shardsByIndex.get(i) : null;
    if (!raw) return { checked: false, reason: `data shard ${i} not held` };
    const part = raw.subarray(80, 80 + capsule.byteLength - at);
    capsule.set(part, at);
    at += part.byteLength;
  }
  const digest = await sha256Hex(capsule);
  if (digest !== pin.capsuleKappa) throw new Error(`Capsule SHA-256 ${digest} is not the pinned ${pin.capsuleKappa}`);
  return { checked: true, capsuleKappa: digest };
}

// OPFS store: <root>/<capsuleKappa>/pin.json and shard-<i>.stch; an in-memory map stands in without OPFS.
export function createKernelStore({ storage = globalThis.navigator?.storage } = {}) {
  if (!storage?.getDirectory) {
    const memory = new Map();
    return {
      write: async (kappa, name, bytes) => void memory.set(keyOf(kappa, name), bytes),
      read: async (kappa, name) => memory.get(keyOf(kappa, name)) ?? null,
      list: async () => {
        const out = new Map();
        for (const key of memory.keys()) {
          const [kappa, name] = key.split("/");
          out.set(kappa, [...(out.get(kappa) ?? []), name]);
        }
        return [...out].map(([kappa, names]) => ({ kappa, names }));
      },
    };
  }
  const top = async () => (await storage.getDirectory()).getDirectoryHandle(OPFS_ROOT, { create: true });
  return {
    async write(kappa, name, bytes) {
      const dir = await (await top()).getDirectoryHandle(kappa, { create: true });
      const w = await (await dir.getFileHandle(name, { create: true })).createWritable();
      await w.write(bytes);
      await w.close();
    },
    async read(kappa, name) {
      try {
        const fh = await (await (await top()).getDirectoryHandle(kappa)).getFileHandle(name);
        return new Uint8Array(await (await fh.getFile()).arrayBuffer());
      } catch {
        return null;
      }
    },
    async list() {
      const out = [];
      for await (const [kappa, handle] of (await top()).entries()) {
        if (handle.kind !== "directory" || !HEX64.test(kappa)) continue;
        const names = [];
        for await (const [name] of handle.entries()) names.push(name);
        out.push({ kappa, names });
      }
      return out;
    },
  };
}

// A `verdant/catalog-pin/1` catalog (VE-86), checked as the engine's CatalogPin is: known fields only, so it
// names no carrier, Verdant names, SHA-256 kappas, each named once, and the kernel shared.
export function parseCatalogPin(text) {
  const c = typeof text === "string" ? JSON.parse(text) : text;
  const only = (o, keys) => Object.keys(o ?? {}).every((k) => keys.includes(k));
  const refs = [c?.kernel, ...(Array.isArray(c?.entries) ? c.entries : [null])];
  const names = refs.map((r) => r?.name);
  if (c?.spec !== "verdant/catalog-pin/1" || !only(c, ["spec", "name", "kernel", "entries"]) || !NAME.test(c.name) || new Set(names).size < names.length
    || c.kernel?.visibility !== "shared" || !refs.every((r) => only(r, ["name", "capsuleKappa", "visibility"]) && NAME.test(r.name) && HEX64.test(r.capsuleKappa) && /^(shared|private)$/.test(r.visibility))) {
    throw new Error("Not a verdant/catalog-pin/1 catalog: known fields only (it names no carrier), Verdant names, SHA-256 kappas, each once, the kernel shared");
  }
  return c;
}

// One browser's custody: imports dropped files, keeps what verifies, reloads it when reopened, answers peers.
export function createKernelCustody({ store = createKernelStore(), budgetOverrides = {}, onEvent = null } = {}) {
  const pins = new Map();
  const held = new Map();
  const budget = createResourceAdmissionLedger(budgetOverrides);
  const emit = emitter(onEvent);

  function hold(pin) {
    pins.set(pin.capsuleKappa, pin);
    if (!held.has(pin.capsuleKappa)) held.set(pin.capsuleKappa, new Map());
  }

  async function keep(pin, raw) {
    const shard = await verifyKernelShard(pin, raw);
    budget.reserve({ requests: 1, storageBytes: raw.byteLength, computeSteps: 1 });
    held.get(pin.capsuleKappa).set(shard.index, raw);
    return shard.index;
  }

  async function addPin(pinText) {
    const pin = parseKernelPin(pinText);
    hold(pin);
    await store.write(pin.capsuleKappa, "pin.json", new TextEncoder().encode(JSON.stringify(pin)));
    emit("pin-added", { name: pin.name, capsuleKappa: pin.capsuleKappa });
    return pin;
  }

  async function addShard(rawBytes) {
    const u8 = rawBytes instanceof Uint8Array ? rawBytes : new Uint8Array(rawBytes);
    const kappa = toHex(u8.subarray(16, 48));
    const pin = pins.get(kappa);
    if (!pin) throw new Error(`No pin held for capsule ${kappa}`);
    const index = await keep(pin, u8);
    await store.write(kappa, `shard-${index}.stch`, u8);
    emit("shard-held", { name: pin.name, index, bytes: u8.byteLength });
    return { capsuleKappa: kappa, index };
  }

  async function importFiles(files) {
    const list = [...files];
    for (const f of list.filter((f) => f.name.endsWith(".json"))) await addPin(await f.text());
    const refused = [];
    for (const f of list.filter((f) => f.name.endsWith(".stch"))) {
      await addShard(new Uint8Array(await f.arrayBuffer())).catch((err) => refused.push({ file: f.name, reason: errText(err) }));
    }
    const results = [];
    for (const entry of inventory()) {
      results.push({ ...entry, capsule: await verifyCapsuleFromDataShards(pins.get(entry.capsuleKappa), held.get(entry.capsuleKappa)) });
    }
    emit("imported", { results, refused });
    return { results, refused };
  }

  async function restore() {
    for (const { kappa, names } of await store.list()) {
      const pinBytes = await store.read(kappa, "pin.json");
      const pin = pinBytes && parseKernelPin(new TextDecoder().decode(pinBytes));
      if (pin?.capsuleKappa !== kappa) continue;
      hold(pin);
      for (const name of names.filter((n) => SHARD_FILE.test(n))) {
        await keep(pin, await store.read(kappa, name)).catch(() => {});
      }
    }
    return inventory();
  }

  function inventory() {
    return [...pins.values()].map((pin) => ({ name: pin.name, capsuleKappa: pin.capsuleKappa, held: sorted(held.get(pin.capsuleKappa)) }));
  }

  const shardBytes = (kappa, index) => held.get(kappa)?.get(index) ?? null;
  const pinOf = (kappa) => pins.get(kappa) ?? null;
  const pinText = (kappa) => (pins.has(kappa) ? JSON.stringify(pins.get(kappa)) : null);

  // The catalogs this browser subscribes to (VE-86) name the capsules whose pins it takes from peers.
  const subscribed = new Set();
  const subscribe = (text) => {
    const c = parseCatalogPin(text);
    for (const r of [c.kernel, ...c.entries]) subscribed.add(r.capsuleKappa);
  };
  const wants = (kappa) => subscribed.has(kappa);

  return { addPin, addShard, importFiles, restore, inventory, shardBytes, pinOf, pinText, subscribe, wants, budget };
}

// The kernel protocol on one RTCDataChannel: JSON `have` / `want` / `shard` / `refuse`, then shard bytes in
// <= 16 KiB binary messages. Sends wait on `bufferedamountlow`; a received shard must be the one asked for.
export function attachKernelChannel(channel, custody, { peerPrismId = "", onEvent = null, idleMs = KERNEL_IDLE_MS, listen = true } = {}) {
  channel.binaryType = "arraybuffer";
  channel.bufferedAmountLowThreshold = KERNEL_SEND_LOW_BYTES;
  const emit = emitter(onEvent);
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
        channel.send(raw.subarray(at, at + KERNEL_CHUNK_BYTES));
      }
      emit("shard-served", { peerPrismId, capsuleKappa: kappa, index, bytes: raw.byteLength });
    } catch (err) {
      try { sendJson({ t: "refuse", capsuleKappa: kappa, index, reason: errText(err) }); } catch {}
    }
  }

  // Settling a request also drops a transfer in progress for it, so a late chunk cannot complete it.
  function settle(key, err, value) {
    const w = waiting.get(key);
    if (!w) return;
    waiting.delete(key);
    clearTimeout(w.timer);
    if (incoming?.key === key) incoming = null;
    if (err) w.reject(err);
    else w.resolve(value);
  }

  function touch(key) {
    const w = waiting.get(key);
    if (!w) return;
    clearTimeout(w.timer);
    w.timer = setTimeout(() => settle(key, new Error(`Peer sent nothing for ${idleMs} ms`)), idleMs);
  }

  async function finish({ key, capsuleKappa, index, buf }) {
    incoming = null;
    try {
      if (toHex(buf.subarray(16, 48)) !== capsuleKappa || buf[10] !== index) throw new Error(`Peer sent a different shard than ${key}`);
      settle(key, null, await custody.addShard(buf));
    } catch (err) {
      settle(key, err);
    }
  }

  function receive(data) {
    if (typeof data === "string") {
      let msg;
      try { msg = JSON.parse(data); } catch { return; }
      const key = keyOf(msg.capsuleKappa, msg.index);
      if (msg.t === "have" && Array.isArray(msg.inventory)) {
        remoteInventory = msg.inventory;
        emit("peer-inventory", { peerPrismId, inventory: remoteInventory });
      } else if (msg.t === "want" && msg.index === "pin") {
        const pin = custody.pinText(msg.capsuleKappa);
        sendJson({ ...msg, t: pin ? "pin" : "refuse", pin, reason: "not held" });
      } else if (msg.t === "pin" && waiting.has(key)) {
        settle(key, null, acceptPin(msg.capsuleKappa, msg.pin));
      } else if (msg.t === "want" && HEX64.test(String(msg.capsuleKappa)) && Number.isInteger(msg.index)) {
        sending = sending.then(() => serve(msg.capsuleKappa, msg.index));
      } else if (msg.t === "shard" && waiting.has(key) && !incoming) {
        const want = kernelShardByteLen(custody.pinOf(msg.capsuleKappa));
        if (msg.bytes !== want) return settle(key, new Error(`Peer announced ${msg.bytes} bytes, the pin's shards are ${want}`));
        incoming = { key, capsuleKappa: msg.capsuleKappa, index: msg.index, buf: new Uint8Array(want), at: 0 };
        touch(key);
      } else if (msg.t === "refuse") {
        settle(key, new Error(`Peer refused ${msg.capsuleKappa}/${msg.index}: ${msg.reason}`));
      }
      return;
    }
    if (!incoming) return;
    const chunk = new Uint8Array(data);
    if (incoming.at + chunk.byteLength > incoming.buf.byteLength) return settle(incoming.key, new Error("Peer sent more bytes than it announced"));
    incoming.buf.set(chunk, incoming.at);
    incoming.at += chunk.byteLength;
    touch(incoming.key);
    if (incoming.at === incoming.buf.byteLength) finish(incoming);
  }

  if (listen) channel.addEventListener("message", ({ data }) => receive(data));

  const announce = () => sendJson({ t: "have", inventory: custody.inventory() });

  // A pin the peer carries is kept only if this browser asked for it and it names the asked-for capsule.
  async function acceptPin(kappa, text) {
    if (parseKernelPin(text).capsuleKappa !== kappa) throw new Error(`Peer sent a pin for another capsule than ${kappa}`);
    return custody.addPin(text);
  }

  // `index` is a shard index, or "pin" for the capsule's pin.
  function want(capsuleKappa, index) {
    if (index !== "pin" && !custody.pinOf(capsuleKappa)) return Promise.reject(new Error(`No pin held for capsule ${capsuleKappa}`));
    const key = keyOf(capsuleKappa, index);
    if (waiting.has(key)) return Promise.reject(new Error(`Already waiting for ${key}`));
    return new Promise((resolve, reject) => {
      waiting.set(key, { resolve, reject, timer: null });
      touch(key);
      sendJson({ t: "want", capsuleKappa, index });
    });
  }

  // Fetches the data shards 0..k-1 this browser lacks (they are what rebuild the capsule here), first taking
  // from the peer the pin of each capsule a subscribed catalog names and this browser does not hold yet.
  async function fillFromPeer() {
    const got = [];
    for (const entry of remoteInventory) {
      if (!custody.pinOf(entry.capsuleKappa) && custody.wants(entry.capsuleKappa)) await want(entry.capsuleKappa, "pin");
      const pin = custody.pinOf(entry.capsuleKappa);
      if (!pin || !Array.isArray(entry.held)) continue;
      const mine = new Set(custody.inventory().find((e) => e.capsuleKappa === pin.capsuleKappa).held);
      for (let index = 0; index < pin.dataShardsK; index++) {
        if (!mine.has(index) && entry.held.includes(index)) got.push(await want(pin.capsuleKappa, index));
      }
    }
    return got;
  }

  return { announce, want, fillFromPeer, receive, remoteInventory: () => remoteInventory };
}
