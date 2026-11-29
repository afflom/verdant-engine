// VE-95: the forge page creates a branch from main and gives the capsule the native commit and
// hosting give; naming `from` for a branch that exists, or a missing `from`, commits nothing.
// Usage: node check-forge-branch.mjs <dir with pin.json and data shards> <expected kappa>
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createKernelStore } from "../../../../site/stitch-kernel.mjs";
import { createForge, loadForgeWasm } from "../../../../site/forge/forge.mjs";
import { capsuleAt, viewRead } from "../../../../site/forge/view/view-read.mjs";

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
// The pin's closure counts the new branch, as the native hosting's does, so a fetch accepts it.
const native = JSON.parse(readFileSync(join(dir, "expected.json"), "utf8"));
const canon = (v) => JSON.stringify(Object.keys(v).sort().reduce((o, k) => ((o[k] = v[k]), o), {}));
if (canon(out.pin.closure) !== canon(native.closure)) fail(`the pin's closure ${canon(out.pin.closure)} is not the native ${canon(native.closure)}`);
if (canon(out.pin.refs) !== canon(native.refs)) fail("the pin's refs are not the native refs");
const t = await forge.tree(out.pin.capsuleKappa, branch);
if (new TextDecoder().decode(t.read("b.txt")) !== "two\n" || new TextDecoder().decode(t.read("a.txt")) !== "one\n") fail("the new branch's tree is not main's plus b.txt");
// VE-96: the view's capsule/ form reads a held history at a ref (the longest that starts the
// path) or at a ref's head commit, and refuses another commit or a path no ref starts.
const refs = await forge.refs(out.pin.capsuleKappa);
const main = pin.refs["refs/heads/main"];
const want = (rest, commit, path) => {
  const at = capsuleAt(refs, rest);
  if (at.status !== 200 || at.commit !== commit || at.path !== path) fail(`capsule/${rest} resolved to ${JSON.stringify(at)}`);
  const r = viewRead(forge, at.commit, at.commit, at.path);
  return r.status === 200 ? new TextDecoder().decode(r.bytes) : null;
};
if (want(`${branch}/b.txt`, out.commit, "b.txt") !== "two\n") fail("capsule/<branch>/b.txt did not serve the branch's file");
if (want("refs/heads/main/a.txt", main, "a.txt") !== "one\n") fail("capsule/refs/heads/main/a.txt did not serve main's file");
if (want("refs/heads/main/b.txt", main, "b.txt") !== null) fail("main served the branch's file");
if (want(`${out.commit}/b.txt`, out.commit, "b.txt") !== "two\n") fail("capsule/<commit>/b.txt did not serve the file");
for (const rest of ["0000000000000000000000000000000000000000/a.txt", "refs/heads/gone/a.txt", "a.txt"]) {
  if (capsuleAt(refs, rest).status === 200) fail(`capsule/${rest} was not refused`);
}
console.log(`forge-branch: VERIFIED ${pin.name} ${branch}`);
