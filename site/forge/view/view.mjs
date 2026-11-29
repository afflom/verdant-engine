// The forge view (VE-89): opens a page out of a history this origin holds, at
// ?capsule=<kappa>&branch=<ref>&path=<file>. Its service worker answers every request under
// ./tree/<commit>/ from this page's open history, read through the engine's commit module, so the
// page's own module imports resolve inside the same tree, on this origin, with its OPFS.
import { createForge, loadForgeWasm } from "../forge.mjs";
import { viewRead } from "./view-read.mjs";

const log = document.getElementById("log");
const q = new URLSearchParams(location.search);
try {
  const capsule = q.get("capsule") || "";
  const forge = createForge({ wasm: await loadForgeWasm() });
  const tree = await forge.tree(capsule, q.get("branch") || "refs/heads/main");
  globalThis.verdantForge = forge;
  navigator.serviceWorker.addEventListener("message", (e) => {
    if (e.data?.type !== "VERDANT_VIEW_READ") return;
    let reply;
    try {
      reply = viewRead(forge, tree.commit, e.data.commit, e.data.path);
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
