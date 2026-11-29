// The forge page (VE-89): exposes `verdantForge` (open, read, list, write) to the agent driving
// this tab, such as Claude in Chrome, over the histories this origin's kernel page holds.
import { createForge, loadForgeWasm } from "./forge.mjs";

try { await navigator.storage?.persist?.(); } catch {}
const log = document.getElementById("log");
try {
  globalThis.verdantForge = createForge({ wasm: await loadForgeWasm() });
  log.textContent = "Ready: verdantForge.tree(capsuleKappa) reads a head; verdantForge.write({ capsuleKappa, puts, deletes, message, author, gates, sign }) commits.";
} catch (err) {
  log.textContent = `The commit module did not load: ${err?.message || err}`;
}
