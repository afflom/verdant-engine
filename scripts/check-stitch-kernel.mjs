// VE-83 check: a browser imports pinned kernel shards dropped in as files, keeps only what verifies,
// and a second browser fills itself from the first over a data channel. Usage:
//   node scripts/check-stitch-kernel.mjs <dir with pin.json and shard-*.stch>
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { createKernelCustody, createKernelStore, attachKernelChannel, verifyCapsuleFromDataShards, KERNEL_CHUNK_BYTES } from "../site/stitch-kernel.mjs";

const dir = process.argv[2];
const fail = (msg) => {
  console.error(`stitch-kernel: FAILED ${msg}`);
  process.exit(1);
};
const memoryStore = () => createKernelStore({ storage: null });
const fileOf = (name) => new File([readFileSync(join(dir, name))], name);
const names = readdirSync(dir).filter((n) => n === "pin.json" || n.endsWith(".stch")).sort();
const pinText = readFileSync(join(dir, "pin.json"), "utf8");

// A pair of in-process data channels: each send arrives once, in order, on the other side.
function channelPair() {
  const make = () => Object.assign(new EventTarget(), { binaryType: "blob", sent: 0, maxMessage: 0 });
  const a = make();
  const b = make();
  const wire = (from, to) => {
    from.send = (data) => {
      const copy = typeof data === "string" ? data : data.slice().buffer;
      from.sent += 1;
      from.maxMessage = Math.max(from.maxMessage, typeof data === "string" ? data.length : data.byteLength);
      queueMicrotask(() => to.dispatchEvent(Object.assign(new Event("message"), { data: copy })));
    };
  };
  wire(a, b);
  wire(b, a);
  return [a, b];
}

// 1. Import: every shard verifies, and the data shards rebuild the pinned capsule.
const seeder = createKernelCustody({ store: memoryStore(), budgetOverrides: { storageBytes: 2 ** 40, transferBytes: 2 ** 40 } });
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
await new Promise((r) => setTimeout(r, 10));
const got = await joining.fillFromPeer();
const pin = other.pinOf(result.capsuleKappa);
if (got.length !== pin.dataShardsK) fail(`peer fill fetched ${got.length} shards, wanted ${pin.dataShardsK}`);
const held = new Map(other.inventory()[0].held.map((i) => [i, other.shardBytes(pin.capsuleKappa, i)]));
const capsule = await verifyCapsuleFromDataShards(pin, held);
if (!capsule.checked) fail(`peer-filled capsule not checked: ${capsule.reason}`);
if (left.maxMessage > KERNEL_CHUNK_BYTES) fail(`sent a ${left.maxMessage}-byte message over ${KERNEL_CHUNK_BYTES}`);

// 4. A peer that sends a corrupted shard is refused.
const [evilEnd, victimEnd] = channelPair();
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

// 5. Restore: a reopened browser reloads and re-checks what its store kept.
const keptStore = memoryStore();
const first = createKernelCustody({ store: keptStore, budgetOverrides: { storageBytes: 2 ** 40 } });
await first.importFiles(names.map(fileOf));
const reopened = createKernelCustody({ store: keptStore, budgetOverrides: { storageBytes: 2 ** 40 } });
const restored = await reopened.restore();
if (restored[0]?.held.length !== result.held.length) fail(`restore kept ${restored[0]?.held.length} of ${result.held.length} shards`);

console.log(`stitch-kernel: VERIFIED ${result.repository} capsule=${result.capsuleKappa} imported=${result.held.length} peer-filled=${got.length} messages<=${KERNEL_CHUNK_BYTES}B`);
