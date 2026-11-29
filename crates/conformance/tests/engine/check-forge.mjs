// VE-89 check: the forge page's write, run on the engine's commit code compiled to WebAssembly,
// gives exactly the capsule, shards and pin the engine's native commit and hosting give; its gates
// see the new tree and a failing gate commits nothing; the maintainer signs the new pin. Usage:
//   node crates/conformance/tests/engine/check-forge.mjs <dir with parent/ and expected/>
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createKernelStore } from "../../../../site/stitch-kernel.mjs";
import { createForge, loadForgeWasm } from "../../../../site/forge/forge.mjs";
import { viewRead } from "../../../../site/forge/view/view-read.mjs";
import * as Prism from "../../../../identity/prism-id.mjs";
import { signPin, verifyPinSignature } from "../../../../identity/pin-signature.mjs";

const dir = process.argv[2];
const fail = (msg) => {
  console.error(`forge: FAILED ${msg}`);
  process.exit(1);
};
const td = new TextDecoder();
const canon = (v) => (v && typeof v === "object" && !Array.isArray(v) ? JSON.stringify(Object.fromEntries(Object.keys(v).sort().map((k) => [k, JSON.parse(canon(v[k]))]))) : JSON.stringify(v));
const pinAt = (side) => JSON.parse(readFileSync(join(dir, side, "pin.json"), "utf8"));
const parent = pinAt("parent");
const expected = pinAt("expected");

const store = createKernelStore({ storage: null });
await store.write(parent.capsuleKappa, "pin.json", readFileSync(join(dir, "parent", "pin.json")));
for (let i = 0; i < parent.dataShardsK; i++) await store.write(parent.capsuleKappa, `shard-${i}.stch`, new Uint8Array(readFileSync(join(dir, "parent", `shard-${i}.stch`))));
const forge = createForge({ wasm: await loadForgeWasm(new Uint8Array(readFileSync(new URL("../../../../site/forge/verdant-vcs.wasm", import.meta.url)))), store });

// Reading the held history: files, modes and listings at the head commit.
await forge.open(parent.capsuleKappa);
const head = parent.refs["refs/heads/main"];
if (td.decode(forge.read(head, "a/run.sh")) !== "echo one\n") fail("a/run.sh does not read back");
if (forge.read(head, "a/b") !== null || forge.read(head, "nope.txt") !== null) fail("a directory or a missing path read as a file");
const listed = JSON.stringify(forge.list(head, "a"));
if (listed !== JSON.stringify(["a/b/big.txt", "a/run.sh"])) fail(`list a gave ${listed}`);

const headTree = await forge.tree(parent.capsuleKappa);
if (headTree.commit !== head || JSON.stringify(headTree.list("")) !== JSON.stringify(["a.txt", "a/b/big.txt", "a/run.sh", "gone/only.txt"])) fail(`tree gave ${JSON.stringify(headTree.list(""))}`);

const change = {
  capsuleKappa: parent.capsuleKappa,
  puts: [{ path: "a/c/new.txt", bytes: "new\n" }, { path: "a/run.sh", bytes: "echo two\n" }],
  deletes: ["gone/only.txt"],
  message: "Three changes\n",
  author: "Verdant Observer <stitch://verdant/observer>",
  time: 1764374400,
};

// A failing gate commits nothing: no capsule, shard or pin is written.
const held = JSON.stringify(await store.list());
const refused = await forge.write({ ...change, gates: [async (tree) => ({ name: "no-new-files", passed: tree.read("a/c/new.txt") === null, report: "a/c/new.txt is new" })] });
if (refused.ok || refused.gates[0].passed !== false) fail(`a failing gate did not stop the write: ${JSON.stringify(refused)}`);
const thrown = await forge.write({ ...change, gates: [async () => { throw new Error("gate crashed"); }] });
if (thrown.ok || !/gate crashed/.test(thrown.gates[0].report)) fail("a gate that threw did not stop the write");
if (JSON.stringify(await store.list()) !== held) fail("a refused write left something in the store");

// The gates see the new tree; the write gives the natively hosted capsule, shard for shard.
const owner = await Prism.createPrism();
let seen = null;
const gate = async (tree) => {
  seen = { list: tree.list("a"), run: td.decode(tree.read("a/run.sh")), gone: tree.read("gone/only.txt") };
  return { name: "tree", passed: true, report: "ok" };
};
const out = await forge.write({ ...change, gates: [gate], sign: (pin, parentCapsuleKappa) => signPin(owner, pin, { parentCapsuleKappa }) });
if (!out.ok) fail(`write refused: ${JSON.stringify(out.gates)}`);
if (JSON.stringify(seen) !== JSON.stringify({ list: ["a/b/big.txt", "a/c/new.txt", "a/run.sh"], run: "echo two\n", gone: null })) fail(`the gate saw ${JSON.stringify(seen)}`);
for (const key of ["capsuleKappa", "capsuleByteLen", "head", "refs", "closure"]) {
  if (canon(out.pin[key]) !== canon(expected[key])) fail(`pin ${key} is ${JSON.stringify(out.pin[key])}, native gave ${JSON.stringify(expected[key])}`);
}
if (out.commit !== expected.refs["refs/heads/main"] || out.parentCapsuleKappa !== parent.capsuleKappa) fail("the write names another commit or parent");
for (let i = 0; i < expected.totalShardsN; i++) {
  const mine = await store.read(out.pin.capsuleKappa, `shard-${i}.stch`);
  const native = new Uint8Array(readFileSync(join(dir, "expected", `shard-${i}.stch`)));
  if (!mine || Buffer.compare(Buffer.from(mine), Buffer.from(native)) !== 0) fail(`shard ${i} differs from the native shard`);
}
const stored = JSON.parse(td.decode(await store.read(out.pin.capsuleKappa, "pin.json")));
if (stored.capsuleKappa !== expected.capsuleKappa) fail("the stored pin is not the new pin");
const verdict = await verifyPinSignature(out.signature, out.pin, { maintainer: owner.prism, parentCapsuleKappa: parent.capsuleKappa });
if (verdict.maintainer !== owner.prism) fail("the new pin's signature does not verify");

// VE-90: the diff of the write is git's: one addition, one modification with its hunk, one deletion.
const changes = await forge.diff(out.pin.capsuleKappa, head, "refs/heads/main");
const shape = changes.map((c) => `${c.status} ${c.path}`).join(", ");
if (shape !== "A a/c/new.txt, M a/run.sh, D gone/only.txt") fail(`the diff gave ${shape}`);
const run = changes[1].hunks;
const hunk = run.length === 1 ? run[0] : {};
const hunkLines = (hunk.lines ?? []).map((l) => `${l.op}${l.text}`).join("|");
if ([hunk.oldStart, hunk.oldCount, hunk.newStart, hunk.newCount].join(",") !== "1,1,1,1" || hunkLines !== "-echo one|+echo two") fail(`a/run.sh diffs as ${JSON.stringify(run)}`);
let diffRefused = false;
try { await forge.diff(out.pin.capsuleKappa, head, "0".repeat(head.length)); } catch { diffRefused = true; }
if (!diffRefused) fail("a diff to a missing commit was not refused");

// The forge view serves a file of the open head with its media type, and nothing else.
const served = viewRead(forge, out.commit, out.commit, "a/c/new.txt");
if (served.status !== 200 || td.decode(served.bytes) !== "new\n" || !served.type.startsWith("text/plain")) fail(`the view served ${JSON.stringify(served)}`);
for (const [commit, path, status] of [[head, "a/c/new.txt", 404], [out.commit, "a/../a.txt", 400], [out.commit, "a/b", 404], [out.commit, "none.txt", 404]]) {
  if (viewRead(forge, out.commit, commit, path).status !== status) fail(`the view did not refuse ${commit.slice(0, 8)} ${path}`);
}

// A fresh page reopens the new capsule from the shards the write left in the store.
const wasmBytes = new Uint8Array(readFileSync(new URL("../../../../site/forge/verdant-vcs.wasm", import.meta.url)));
const fresh = createForge({ wasm: await loadForgeWasm(wasmBytes), store });
await fresh.open(expected.capsuleKappa);
if (td.decode(fresh.read(out.commit, "a/c/new.txt")) !== "new\n") fail("the new capsule does not reopen from the store");
// A held shard that no longer rebuilds the pinned capsule is refused when the history opens.
const bad = createKernelStore({ storage: null });
for (const name of ["pin.json", ...Array.from({ length: parent.dataShardsK }, (_, i) => `shard-${i}.stch`)]) {
  const bytes = new Uint8Array(await store.read(parent.capsuleKappa, name));
  if (name === "shard-1.stch") bytes[bytes.length - 1] ^= 1;
  await bad.write(parent.capsuleKappa, name, bytes);
}
let tamperRefused = false;
try { await createForge({ wasm: await loadForgeWasm(wasmBytes), store: bad }).open(parent.capsuleKappa); } catch { tamperRefused = true; }
if (!tamperRefused) fail("a tampered shard opened");

// The next write builds on the new head held in memory.
const again = await forge.write({ ...change, capsuleKappa: expected.capsuleKappa, puts: [{ path: "a.txt", bytes: "second\n" }], deletes: [], message: "Second\n" });
if (!again.ok || again.parentCapsuleKappa !== expected.capsuleKappa) fail("a second write did not follow the first");
if (td.decode(forge.read(again.commit, "a/c/new.txt")) !== "new\n") fail("the second commit lost the first commit's file");
// A change that names an unknown branch is refused by the engine.
let branchRefused = false;
try { await forge.write({ ...change, capsuleKappa: again.pin.capsuleKappa, branch: "refs/heads/none" }); } catch { branchRefused = true; }
if (!branchRefused) fail("a write to an unknown branch was not refused");

console.log(`forge: VERIFIED ${expected.name} capsule=${expected.capsuleKappa} shards=${expected.totalShardsN}`);
