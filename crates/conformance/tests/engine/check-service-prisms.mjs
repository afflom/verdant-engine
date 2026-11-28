// VE-84 check: the frame's own decoders rebuild the kernel capsule from its shards, read the service
// pins the kernel carries, and rebuild every service Prism from parity shards alone. Usage:
//   node crates/conformance/tests/engine/check-service-prisms.mjs <release dir>
import { readFileSync } from "node:fs";
import { join } from "node:path";

// The frame boots itself on import; give it a document that is still loading so it waits.
globalThis.document = { readyState: "loading", addEventListener() {} };
const frame = await import("../../../../site/frame/frame-boot.mjs");

const dir = process.argv[2];
const fail = (msg) => {
  console.error(`service-prisms: FAILED ${msg}`);
  process.exit(1);
};
const td = new TextDecoder();
const rebuild = async (files, k) => {
  const shards = [];
  for (const f of files.slice(k)) shards.push(await frame.parseAndVerifyStch2Shard(readFileSync(join(dir, "shards", f))));
  return frame.verifyAndUnpackHoloCapsule(await frame.recoverKofNShards(shards));
};

const pin = JSON.parse(readFileSync(join(dir, "frame-pin.json"), "utf8"));
const kernel = await rebuild(pin.shardFiles, pin.dataShardsK);
if (kernel.capsuleSha256Hex !== pin.releaseKappaHex) fail("kernel kappa differs from frame-pin.json");
const pinsFile = kernel.files.find((f) => f.path === "generated/service-pins.json");
if (!pinsFile) fail("kernel carries no service pins");
const services = JSON.parse(td.decode(pinsFile.bytes));
const parts = Object.keys(services);
for (const [part, sp] of Object.entries(services)) {
  if (kernel.files.some((f) => f.path.startsWith(`${part}/`))) fail(`kernel still holds ${part}/ files`);
  const svc = await rebuild(sp.shardFiles, sp.dataShardsK);
  if (svc.capsuleSha256Hex !== sp.capsuleKappa) fail(`${part} kappa differs from the kernel's pin`);
  if (!svc.files.length || svc.files.some((f) => !f.path.startsWith(`${part}/`))) fail(`${part} holds files outside ${part}/`);
}
console.log(`service-prisms: VERIFIED kernel=${kernel.capsuleSha256Hex} files=${kernel.files.length} services=${parts.join(",")}`);
