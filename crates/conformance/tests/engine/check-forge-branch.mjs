// VE-95: the forge page creates a branch from main and gives the capsule the native commit and
// hosting give; naming `from` for a branch that exists, or a missing `from`, commits nothing.
// Usage: node check-forge-branch.mjs <dir with pin.json and data shards> <expected kappa>
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createKernelStore } from "../../../../site/stitch-kernel.mjs";
import { createForge, loadForgeWasm } from "../../../../site/forge/forge.mjs";

const [dir, expected] = process.argv.slice(2);
const fail = (m) => { console.error(`forge-branch: ${m}`); process.exit(1); };
const pin = JSON.parse(readFileSync(join(dir, "pin.json"), "utf8"));
const store = createKernelStore({ storage: null });
await store.write(pin.capsuleKappa, "pin.json", readFileSync(join(dir, "pin.json")));
for (let i = 0; i < pin.dataShardsK; i++) await store.write(pin.capsuleKappa, `shard-${i}.stch`, new Uint8Array(readFileSync(join(dir, `shard-${i}.stch`))));
const forge = createForge({ wasm: await loadForgeWasm(new Uint8Array(readFileSync(new URL("../../../../site/forge/verdant-vcs.wasm", import.meta.url)))), store });
const branch = "refs/heads/claude/browser-kernel-stack";
const base = { capsuleKappa: pin.capsuleKappa, puts: [{ path: "b.txt", bytes: "two\n" }], message: "Branch\n", author: "Verdant Observer <stitch://verdant/observer>", time: 1764374400, gates: [async () => ({ passed: true })] };
const refused = async (args, why) => { try { await forge.write({ ...base, ...args }); } catch { return; } fail(`${why} was not refused`); };
await refused({ branch: "refs/heads/main", from: "refs/heads/main" }, "from on an existing branch");
await refused({ branch, from: "refs/heads/gone" }, "a missing from");
await refused({ branch }, "a write on a branch that does not exist");
const out = await forge.write({ ...base, branch, from: "refs/heads/main" });
if (!out.ok) fail("the branch write was refused");
if (out.pin.refs["refs/heads/main"] !== pin.refs["refs/heads/main"]) fail("main moved");
if (out.pin.refs[branch] !== out.commit) fail("the new branch is not at the new commit");
if (out.pin.capsuleKappa !== expected) fail(`the write gave capsule ${out.pin.capsuleKappa}, not the native ${expected}`);
const t = await forge.tree(out.pin.capsuleKappa, branch);
if (new TextDecoder().decode(t.read("b.txt")) !== "two\n" || new TextDecoder().decode(t.read("a.txt")) !== "one\n") fail("the new branch's tree is not main's plus b.txt");
console.log(`forge-branch: VERIFIED ${pin.name} ${branch}`);
