// The forge view's service worker (VE-89, VE-96): answers ./tree/<commit>/<path> from the view
// page that holds the open history, and ./capsule/<kappa>/<commit or ref>/<path> from any history
// this origin holds, so a page in one history imports another's modules on this origin.
self.addEventListener("install", (e) => e.waitUntil(self.skipWaiting()));
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  const tree = new URL("tree/", self.registration.scope);
  const capsule = new URL("capsule/", self.registration.scope);
  if (url.origin !== tree.origin) return;
  let message;
  if (url.pathname.startsWith(tree.pathname)) {
    const [commit, ...rest] = decodeURIComponent(url.pathname.slice(tree.pathname.length)).split("/");
    message = { type: "VERDANT_VIEW_READ", commit, path: rest.join("/") };
  } else if (url.pathname.startsWith(capsule.pathname)) {
    const [kappa, ...rest] = decodeURIComponent(url.pathname.slice(capsule.pathname.length)).split("/");
    message = { type: "VERDANT_VIEW_READ", capsule: kappa, at: rest.join("/") };
  } else return;
  e.respondWith((async () => {
    const scope = new URL(self.registration.scope).pathname;
    const hosts = (await self.clients.matchAll({ type: "window", includeUncontrolled: true })).filter((c) => {
      const p = new URL(c.url).pathname;
      return p === scope || p === `${scope}index.html`;
    });
    if (!hosts.length) return new Response("Open the forge view page first", { status: 503 });
    const ask = (host) => new Promise((resolve) => {
      const ch = new MessageChannel();
      ch.port1.onmessage = (m) => resolve(m.data);
      host.postMessage(message, [ch.port2]);
    });
    // A tree/ request is answered by the view page whose head is that commit; a capsule/ request
    // by the first view page, which opens that history from this origin's store.
    let reply = { status: 404, error: `no open view holds ${message.commit}` };
    for (const host of hosts) {
      reply = await ask(host);
      if (reply.status !== 404 || !reply.error?.startsWith("only ")) break;
    }
    if (reply.status !== 200) return new Response(reply.error || "not found", { status: reply.status, headers: { "Content-Type": "text/plain; charset=utf-8" } });
    return new Response(reply.bytes, { status: 200, headers: { "Content-Type": reply.type, "Cache-Control": "no-store", "X-Verdant-Forge-View": reply.commit || message.commit } });
  })());
});
