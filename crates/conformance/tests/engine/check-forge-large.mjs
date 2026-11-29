// VE-94: a browser write on a 32 MiB history grows the forge module's memory by less than the
// pack, and gives the capsule the native commit and hosting give.
// Usage: node check-forge-large.mjs <dir with pin.json and data shards> <pack bytes> <expected kappa>
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createKernelStore } from "../../../../site/stitch-kernel.mjs";
import { createForge, loadForgeWasm } from "../../../../site/forge/forge.mjs";

const [dir, packLen, expected] = process.argv.slice(2);
const fail = (m) => { console.error(`forge-large: ${m}`); process.exit(1); };
const pin = JSON.parse(readFileSync(join(dir, "pin.json"), "utf8"));
const store = createKernelStore({ storage: null });
await store.write(pin.capsuleKappa, "pin.json", readFileSync(join(dir, "pin.json")));
for (let i = 0; i < pin.dataShardsK; i++) await store.write(pin.capsuleKappa, `shard-${i}.stch`, new Uint8Array(readFileSync(join(dir, `shard-${i}.stch`))));
const wasm = await loadForgeWasm(new Uint8Array(readFileSync(new URL("../../../../site/forge/verdant-vcs.wasm", import.meta.url))));
const forge = createForge({ wasm, store });
await forge.tree(pin.capsuleKappa);
const before = wasm.memory.buffer.byteLength;
const out = await forge.write({
  capsuleKappa: pin.capsuleKappa,
  puts: [{ path: "forge/import/summary.json", bytes: new TextEncoder().encode("{}\n") }],
  message: "Summary\n",
  author: "Verdant Observer <stitch://verdant/observer>",
  time: 1764374400,
  gates: [async () => ({ passed: true })],
});
const grew = wasm.memory.buffer.byteLength - before;
if (!out.ok) fail("the write was refused");
if (grew >= Number(packLen)) fail(`the write grew the module's memory by ${grew} bytes, more than the ${packLen}-byte pack`);
if (out.pin.capsuleKappa !== expected) fail(`the write gave capsule ${out.pin.capsuleKappa}, not the native ${expected}`);
console.log(`forge-large: VERIFIED ${pin.name} pack=${packLen} grew=${grew}`);
