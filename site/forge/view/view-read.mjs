// What the forge view serves for one request (VE-89): only the open history's head commit, only a
// file there (a directory reads as its index.html), with its media type by extension.
const TYPES = {
  html: "text/html; charset=utf-8", mjs: "text/javascript; charset=utf-8", js: "text/javascript; charset=utf-8",
  css: "text/css; charset=utf-8", json: "application/json", wasm: "application/wasm", svg: "image/svg+xml",
  png: "image/png", jpg: "image/jpeg", webp: "image/webp", woff2: "font/woff2", txt: "text/plain; charset=utf-8",
  md: "text/markdown; charset=utf-8", tex: "text/plain; charset=utf-8", holo: "application/octet-stream",
};

export function mediaType(path) {
  const ext = /\.([A-Za-z0-9]+)$/.exec(path)?.[1]?.toLowerCase();
  return TYPES[ext] || "application/octet-stream";
}

export function viewRead(forge, head, commit, path) {
  if (commit !== head) return { status: 404, error: `only ${head} is open here` };
  const clean = String(path || "").replace(/^\/+/, "");
  if (clean.split("/").some((part) => part === ".." || part === ".")) return { status: 400, error: "unsafe path" };
  const target = !clean || clean.endsWith("/") ? `${clean}index.html` : clean;
  const bytes = forge.read(commit, target);
  if (!bytes) return { status: 404, error: `${target} is not a file at ${commit}` };
  return { status: 200, type: mediaType(target), bytes };
}

// Splits a ./capsule/<kappa>/<at>/<path> request (VE-96): <at> is a commit id or a ref of that
// history, matched as the longest ref name the rest of the path starts with. Returns the commit,
// which must be the head of one of the capsule's refs, and the path inside its tree.
export function capsuleAt(refs, rest) {
  const parts = String(rest || "").split("/");
  const heads = new Set(Object.values(refs));
  if (/^[0-9a-f]{40}$/.test(parts[0])) {
    if (!heads.has(parts[0])) return { status: 404, error: `${parts[0]} is not the head of a ref of this history` };
    return { status: 200, commit: parts[0], path: parts.slice(1).join("/") };
  }
  let best = null;
  for (const name of Object.keys(refs)) {
    const n = name.split("/").length;
    if (parts.slice(0, n).join("/") === name && (!best || n > best.n)) best = { name, n };
  }
  if (!best) return { status: 404, error: "no ref of this history starts the path" };
  return { status: 200, commit: refs[best.name], path: parts.slice(best.n).join("/") };
}
