// The forge view's service worker (VE-89): answers ./tree/<commit>/<path> from the view page that
// holds the open history, and nothing else.
self.addEventListener("install", (e) => e.waitUntil(self.skipWaiting()));
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  const base = new URL("tree/", self.registration.scope);
  if (url.origin !== base.origin || !url.pathname.startsWith(base.pathname)) return;
  e.respondWith((async () => {
    const [commit, ...rest] = decodeURIComponent(url.pathname.slice(base.pathname.length)).split("/");
    const scope = new URL(self.registration.scope).pathname;
    const hosts = (await self.clients.matchAll({ type: "window", includeUncontrolled: true })).filter((c) => {
      const p = new URL(c.url).pathname;
      return p === scope || p === `${scope}index.html`;
    });
    if (!hosts.length) return new Response("Open the forge view page first", { status: 503 });
    const ask = (host) => new Promise((resolve) => {
      const ch = new MessageChannel();
      ch.port1.onmessage = (m) => resolve(m.data);
      host.postMessage({ type: "VERDANT_VIEW_READ", commit, path: rest.join("/") }, [ch.port2]);
    });
    // Each view page holds one history; the one whose head is this commit answers.
    let reply = { status: 404, error: `no open view holds ${commit}` };
    for (const host of hosts) {
      reply = await ask(host);
      if (reply.status !== 404 || !reply.error?.startsWith("only ")) break;
    }
    if (reply.status !== 200) return new Response(reply.error || "not found", { status: reply.status, headers: { "Content-Type": "text/plain; charset=utf-8" } });
    return new Response(reply.bytes, { status: 200, headers: { "Content-Type": reply.type, "Cache-Control": "no-store", "X-Verdant-Forge-View": commit } });
  })());
});
