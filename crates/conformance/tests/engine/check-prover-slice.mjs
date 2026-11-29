// VE-97: the forge view answers ./capsule/<prismpm kappa>/<commit>/<path> for a history it does not
// hold from the prover slice, only for the slice's capsule, commit, prefix and named files, and only
// with bytes that are the blob the slice names.
import { readFileSync } from "node:fs";
import { gitBlobId, sliceAt } from "../../../../site/forge/view/view-read.mjs";

const fail = (m) => { console.error(`prover-slice: ${m}`); process.exit(1); };
const dir = new URL("../../../../site/prover/", import.meta.url);
const slice = JSON.parse(readFileSync(new URL("source.json", dir), "utf8"));
const at = (rest, kappa = slice.capsuleKappa) => sliceAt(slice, kappa, rest);
let served = 0;
for (const f of slice.files) {
  const r = at(`${slice.commit}/${slice.prefix}${f.path}`);
  if (r?.status !== 200 || r.path !== f.path || r.blob !== f.blob) fail(`${f.path} was not answered: ${JSON.stringify(r)}`);
  const bytes = new Uint8Array(readFileSync(new URL(f.path, dir)));
  if ((await gitBlobId(bytes)) !== f.blob) fail(`${f.path} is not its blob`);
  served += 1;
}
const first = slice.files[0];
if (at(`${slice.commit}/${slice.prefix}${first.path}`, "0".repeat(64)) !== null) fail("another capsule was answered");
if (at(`${"0".repeat(40)}/${slice.prefix}${first.path}`) !== null) fail("another commit was answered");
if (at(`refs/heads/main/${slice.prefix}${first.path}`) !== null) fail("a ref was answered in place of the pinned commit");
if (at(`${slice.commit}/README.md`)?.status !== 404) fail("a path outside the prefix was answered");
if (at(`${slice.commit}/${slice.prefix}src/not-sliced.mjs`)?.status !== 404) fail("an unnamed file was answered");
const tampered = new Uint8Array(readFileSync(new URL(first.path, dir)));
tampered[0] ^= 1;
if ((await gitBlobId(tampered)) === first.blob) fail("a tampered file kept its blob id");
console.log(`prover-slice: VERIFIED files=${served} commit=${slice.commit}`);
