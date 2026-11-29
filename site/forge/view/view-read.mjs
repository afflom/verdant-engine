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
