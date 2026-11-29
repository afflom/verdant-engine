// VE-83 check: a browser imports pinned kernel shards dropped in as files, keeps only what verifies,
// and a second browser fills itself from the first over a data channel. Usage:
//   node crates/conformance/tests/engine/check-stitch-kernel.mjs <dir with pin.json and shard-*.stch>
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { createKernelCustody, createKernelStore, attachKernelChannel, verifyCapsuleFromDataShards, parseCatalogPin, KERNEL_CHUNK_BYTES } from "../../../../site/stitch-kernel.mjs";

const dir = process.argv[2];
const fail = (msg) => {
  console.error(`stitch-kernel: FAILED ${msg}`);
  process.exit(1);
};
const memoryStore = () => createKernelStore({ storage: null });
const fileOf = (name) => new File([readFileSync(join(dir, name))], name);
const names = readdirSync(dir).filter((n) => n === "pin.json" || n.endsWith(".stch")).sort();
const pinText = readFileSync(join(dir, "pin.json"), "utf8");

// A pair of in-process data channels that model RTCDataChannel's send queue: `bufferedAmount` grows on send,
// drains as the other side receives, fires `bufferedamountlow` at the threshold, and send() throws past 16 MiB
// queued, as browsers do.
const QUEUE_LIMIT = 16 * 1024 * 1024;
// Only the side under test (the first) enforces the limit; hand-written misbehaving peers below send freely.
function channelPair() {
  const make = () => Object.assign(new EventTarget(), { binaryType: "blob", bufferedAmount: 0, bufferedAmountLowThreshold: 0, maxMessage: 0, maxQueued: 0 });
  const a = make();
  const b = make();
  const wire = (from, to) => {
    from.send = (data) => {
      const size = typeof data === "string" ? data.length : data.byteLength;
      if (from === a && from.bufferedAmount + size > QUEUE_LIMIT) throw new Error("OperationError: send queue full");
      const copy = typeof data === "string" ? data : data.slice().buffer;
      from.bufferedAmount += size;
      from.maxQueued = Math.max(from.maxQueued, from.bufferedAmount);
      from.maxMessage = Math.max(from.maxMessage, size);
      setTimeout(() => {
        const before = from.bufferedAmount;
        from.bufferedAmount -= size;
        if (before > from.bufferedAmountLowThreshold && from.bufferedAmount <= from.bufferedAmountLowThreshold) {
          from.dispatchEvent(new Event("bufferedamountlow"));
        }
        to.dispatchEvent(Object.assign(new Event("message"), { data: copy }));
      }, 0);
    };
  };
  wire(a, b);
  wire(b, a);
  return [a, b];
}
const settle = () => new Promise((r) => setTimeout(r, 20));
const big = { storageBytes: 2 ** 40, transferBytes: 2 ** 40 };

// 1. Import: every shard verifies, and the data shards rebuild the pinned capsule.
const seeder = createKernelCustody({ store: memoryStore(), budgetOverrides: big });
const imported = await seeder.importFiles(names.map(fileOf));
const [result] = imported.results;
if (imported.refused.length) fail(`refused a valid shard: ${JSON.stringify(imported.refused)}`);
if (!result?.capsule?.checked) fail(`capsule not checked: ${JSON.stringify(result)}`);

// 2. A tampered shard and a shard for an unpinned capsule are refused.
const shardName = names.find((n) => n.endsWith(".stch"));
const tampered = new Uint8Array(readFileSync(join(dir, shardName)));
tampered[tampered.length - 1] ^= 1;
const other = createKernelCustody({ store: memoryStore(), budgetOverrides: { storageBytes: 2 ** 40, transferBytes: 2 ** 40 } });
await other.addPin(pinText);
await other.addShard(tampered).then(() => fail("tampered shard kept"), () => {});
await createKernelCustody({ store: memoryStore() }).addShard(readFileSync(join(dir, shardName))).then(() => fail("unpinned shard kept"), () => {});

// 3. Peer fill: a browser holding only the pin fetches k shards from the seeder and rebuilds the capsule.
const [left, right] = channelPair();
const serving = attachKernelChannel(left, seeder, { peerPrismId: "prism:check-peer" });
const joining = attachKernelChannel(right, other, { peerPrismId: "prism:check-seeder" });
serving.announce();
await settle();
const got = await joining.fillFromPeer();
const pin = other.pinOf(result.capsuleKappa);
if (got.length !== pin.dataShardsK) fail(`peer fill fetched ${got.length} shards, wanted ${pin.dataShardsK}`);
const held = new Map(other.inventory()[0].held.map((i) => [i, other.shardBytes(pin.capsuleKappa, i)]));
const capsule = await verifyCapsuleFromDataShards(pin, held);
if (!capsule.checked) fail(`peer-filled capsule not checked: ${capsule.reason}`);
if (left.maxMessage > KERNEL_CHUNK_BYTES) fail(`sent a ${left.maxMessage}-byte message over ${KERNEL_CHUNK_BYTES}`);

// 4. A peer that sends a corrupted shard is refused.
const [victimEnd, evilEnd] = channelPair();
const victim = createKernelCustody({ store: memoryStore(), budgetOverrides: { storageBytes: 2 ** 40 } });
await victim.addPin(pinText);
const victimSide = attachKernelChannel(victimEnd, victim);
evilEnd.addEventListener("message", ({ data }) => {
  const msg = JSON.parse(data);
  if (msg.t !== "want") return;
  const raw = seeder.shardBytes(msg.capsuleKappa, msg.index).slice();
  raw[raw.length - 1] ^= 1;
  evilEnd.send(JSON.stringify({ t: "shard", capsuleKappa: msg.capsuleKappa, index: msg.index, bytes: raw.byteLength }));
  for (let at = 0; at < raw.byteLength; at += KERNEL_CHUNK_BYTES) evilEnd.send(raw.subarray(at, at + KERNEL_CHUNK_BYTES));
});
await victimSide.want(pin.capsuleKappa, 0).then(() => fail("corrupted peer shard kept"), () => {});

if (left.maxQueued > QUEUE_LIMIT) fail(`queued ${left.maxQueued} bytes`);

// 4b. A peer that answers with a different (valid) shard, announces a wrong size, or goes silent is refused.
async function liar(answer) {
  const [honest, evil] = channelPair();
  const victim = createKernelCustody({ store: memoryStore(), budgetOverrides: big });
  await victim.addPin(pinText);
  const side = attachKernelChannel(honest, victim, { idleMs: 50 });
  evil.addEventListener("message", ({ data }) => {
    const msg = JSON.parse(data);
    if (msg.t === "want") answer(evil, msg);
  });
  return side.want(pin.capsuleKappa, 0).then(() => true, () => false);
}
const sendShard = (ch, kappa, index) => {
  const raw = seeder.shardBytes(kappa, index);
  ch.send(JSON.stringify({ t: "shard", capsuleKappa: kappa, index: 0, bytes: raw.byteLength }));
  for (let at = 0; at < raw.byteLength; at += KERNEL_CHUNK_BYTES) ch.send(raw.subarray(at, at + KERNEL_CHUNK_BYTES));
};
if (await liar((ch, msg) => sendShard(ch, msg.capsuleKappa, pin.dataShardsK))) fail("a different shard was kept for the one asked");
if (await liar((ch, msg) => ch.send(JSON.stringify({ t: "shard", capsuleKappa: msg.capsuleKappa, index: 0, bytes: 1e12 })))) fail("an oversized shard announcement was accepted");
if (await liar(() => {})) fail("a silent peer was waited on forever");

// 4c. A seeder out of budget answers `refuse` instead of leaving the request pending.
{
  const poor = createKernelCustody({ store: memoryStore(), budgetOverrides: { storageBytes: 2 ** 40, transferBytes: 1 } });
  await poor.importFiles(names.map(fileOf));
  const [p, q] = channelPair();
  attachKernelChannel(p, poor);
  const asker = createKernelCustody({ store: memoryStore(), budgetOverrides: big });
  await asker.addPin(pinText);
  const ok = await attachKernelChannel(q, asker, { idleMs: 5000 }).want(pin.capsuleKappa, 0).then(() => true, (e) => String(e.message));
  if (ok === true || !ok.includes("refused")) fail(`budget-exhausted seeder did not refuse: ${ok}`);
}

// 4d. A browser holding only parity shards fetches the data shards, never more parity.
{
  const parityOnly = createKernelCustody({ store: memoryStore(), budgetOverrides: big });
  await parityOnly.addPin(pinText);
  for (let i = pin.dataShardsK; i < pin.totalShardsN; i++) await parityOnly.addShard(seeder.shardBytes(pin.capsuleKappa, i));
  const [p, q] = channelPair();
  attachKernelChannel(p, seeder).announce();
  const side = attachKernelChannel(q, parityOnly);
  await settle();
  const fetched = await side.fillFromPeer();
  const mine = new Map(parityOnly.inventory()[0].held.map((i) => [i, parityOnly.shardBytes(pin.capsuleKappa, i)]));
  if (fetched.some((g) => g.index >= pin.dataShardsK) || !(await verifyCapsuleFromDataShards(pin, mine)).checked) fail("parity-only browser did not fetch the data shards");
}

// 4e. Carried pins (VE-86): a browser holding nothing but a catalog takes the pin of each capsule the catalog
// names from a peer, then its data shards; it takes no pin the catalog does not name, and a pin for another
// capsule than the one asked for is refused. A catalog that names a carrier is refused.
{
  const zero = "0".repeat(64);
  const catalog = (kappa, extra = {}) => JSON.stringify({ spec: "verdant/catalog-pin/1", name: "stitch://verdant/check-catalog", kernel: { name: "stitch://verdant/engine", capsuleKappa: zero, visibility: "shared" }, entries: [{ name: pin.name, capsuleKappa: kappa, visibility: "shared" }], ...extra });
  const join = async (catalogText, serve = seeder) => {
    const fresh = createKernelCustody({ store: memoryStore(), budgetOverrides: big });
    if (catalogText) fresh.subscribe(catalogText);
    const [p, q] = channelPair();
    attachKernelChannel(p, serve).announce();
    const side = attachKernelChannel(q, fresh, { idleMs: 200 });
    await settle();
    const fetched = await side.fillFromPeer().catch((e) => String(e.message));
    return { fresh, fetched };
  };
  const { fresh, fetched } = await join(catalog(pin.capsuleKappa));
  const mine = new Map((fresh.inventory()[0]?.held ?? []).map((i) => [i, fresh.shardBytes(pin.capsuleKappa, i)]));
  if (fetched.length !== pin.dataShardsK || !(await verifyCapsuleFromDataShards(pin, mine)).checked) fail(`catalog subscriber did not carry the pin and its shards: ${JSON.stringify(fetched)}`);
  const stranger = await join(null);
  if (stranger.fresh.inventory().length) fail("a browser took a pin no catalog of its names");
  const forger = createKernelCustody({ store: memoryStore(), budgetOverrides: big });
  await forger.importFiles(names.map(fileOf));
  forger.pinText = () => JSON.stringify({ ...JSON.parse(pinText), capsuleKappa: zero });
  const forged = await join(catalog(pin.capsuleKappa), forger);
  if (forged.fresh.inventory().length || !String(forged.fetched).includes("another capsule")) fail(`a pin for another capsule was kept: ${forged.fetched}`);
  let carrier = null;
  try { parseCatalogPin(catalog(pin.capsuleKappa, { relays: ["https://example.invalid/"] })); } catch (e) { carrier = String(e.message); }
  if (!carrier?.includes("it names no carrier")) fail("a catalog naming a carrier was accepted");
}

// 5. Restore: a reopened browser reloads and re-checks what its store kept.
const keptStore = memoryStore();
const first = createKernelCustody({ store: keptStore, budgetOverrides: { storageBytes: 2 ** 40 } });
await first.importFiles(names.map(fileOf));
const reopened = createKernelCustody({ store: keptStore, budgetOverrides: { storageBytes: 2 ** 40 } });
const restored = await reopened.restore();
if (restored[0]?.held.length !== result.held.length) fail(`restore kept ${restored[0]?.held.length} of ${result.held.length} shards`);

console.log(`stitch-kernel: VERIFIED ${result.name} capsule=${result.capsuleKappa} imported=${result.held.length} peer-filled=${got.length} messages<=${KERNEL_CHUNK_BYTES}B`);
