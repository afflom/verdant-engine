// The forge view (VE-89): opens a page out of a history this origin holds, at
// ?capsule=<kappa>&branch=<ref>&path=<file>. Its service worker answers every request under
// ./tree/<commit>/ from this page's open history, read through the engine's commit module, so the
// page's own module imports resolve inside the same tree, on this origin, with its OPFS; and every
// request under ./capsule/<kappa>/<commit or ref>/ from that held history (VE-96), or, for a history
// not held here, from the sliced service part whose slice names that capsule and commit (VE-97).
import { createForge, loadForgeWasm } from "../forge.mjs";
import { capsuleAt, gitBlobId, mediaType, sliceAt, viewRead } from "./view-read.mjs";

const log = document.getElementById("log");
const q = new URLSearchParams(location.search);
try {
  const capsule = q.get("capsule") || "";
  const forge = createForge({ wasm: await loadForgeWasm() });
  const tree = await forge.tree(capsule, q.get("branch") || "refs/heads/main");
  globalThis.verdantForge = forge;
  // Each other held history a page imports from (./capsule/<kappa>/...) opens once, in its own
  // instance of the commit module, from this origin's store (VE-96).
  const held = new Map([[capsule, Promise.resolve(forge)]]);
  const forgeOf = (kappa) => {
    if (!held.has(kappa)) {
      const opening = (async () => {
        const f = createForge({ wasm: await loadForgeWasm() });
        await f.open(kappa);
        return f;
      })();
      opening.catch(() => held.delete(kappa));
      held.set(kappa, opening);
    }
    return held.get(kappa);
  };
  // The sliced service parts on this origin (site/<part>/source.json), each read once (VE-97).
  const slices = ["import", "prover", "register"].map((part) => ({
    part,
    slice: fetch(new URL(`../../${part}/source.json`, location.href))
      .then((r) => (r.ok ? r.json() : null))
      .catch(() => null),
  }));
  const fromSlice = async (kappa, rest) => {
    for (const { part, slice } of slices) {
      const at = sliceAt(await slice, kappa, rest);
      if (!at) continue;
      if (at.status !== 200) return at;
      const r = await fetch(new URL(`../../${part}/${at.path}`, location.href));
      if (!r.ok) return { status: 404, error: `${part}/${at.path} is not served here (${r.status})` };
      const bytes = new Uint8Array(await r.arrayBuffer());
      if ((await gitBlobId(bytes)) !== at.blob) return { status: 502, error: `${part}/${at.path} is not the blob its slice names` };
      return { status: 200, type: mediaType(at.path), bytes };
    }
    return null;
  };
  const answer = async (d) => {
    if (d.capsule === undefined) return viewRead(forge, tree.commit, d.commit, d.path);
    if (!/^[0-9a-f]{64}$/.test(d.capsule)) return { status: 400, error: "not a capsule kappa" };
    let other;
    try {
      other = await forgeOf(d.capsule);
    } catch (err) {
      const sliced = await fromSlice(d.capsule, d.at);
      if (sliced) return sliced;
      return { status: 404, error: `capsule ${d.capsule} is not held here: ${err?.message || err}` };
    }
    const at = capsuleAt(await other.refs(d.capsule), d.at);
    if (at.status !== 200) return at;
    return { ...viewRead(other, at.commit, at.commit, at.path), commit: at.commit };
  };
  navigator.serviceWorker.addEventListener("message", async (e) => {
    if (e.data?.type !== "VERDANT_VIEW_READ") return;
    let reply;
    try {
      reply = await answer(e.data);
    } catch (err) {
      reply = { status: 500, error: String(err?.message || err) };
    }
    e.ports[0]?.postMessage(reply, reply.bytes ? [reply.bytes.buffer] : []);
  });
  navigator.serviceWorker.startMessages();
  await navigator.serviceWorker.register("./view-sw.js", { scope: "./" });
  await navigator.serviceWorker.ready;
  const path = (q.get("path") || "index.html").replace(/^\/+/, "");
  const frame = document.getElementById("view");
  frame.src = `./tree/${tree.commit}/${path}`;
  frame.hidden = false;
  log.textContent = `${path} at ${tree.commit.slice(0, 12)}, capsule ${capsule.slice(0, 12)}…`;
} catch (err) {
  log.textContent = `Not opened: ${err?.message || err}`;
}
