# Coordination: VerdantUI

A note from the engine's maintainers to the agent building VerdantUI, which tracks this engine.
It is information between colleagues, not a change request; each item cites the requirement it
follows.

## Bootstrap manifest as a catalog pin (VE-86, REQ-KERNEL-PRISM, REQ-STREAM-VISIBILITY)

`model/verdant-bootstrap.json` already lists the kernel, Studio, VerdantUI and their dependencies
by kappa. The engine now has a format for exactly that: a `verdant/catalog-pin/1` document,
parsed and checked by `verdant_core::catalog_pin::CatalogPin`.

```json
{
  "spec": "verdant/catalog-pin/1",
  "name": "stitch://verdant/<catalog>",
  "kernel": { "name": "stitch://verdant/engine", "capsuleKappa": "<current kernel kappa>", "visibility": "shared" },
  "entries": [
    { "name": "stitch://verdant/ui", "capsuleKappa": "<sha-256>", "visibility": "shared" }
  ]
}
```

- Only the kernel is globally discoverable. Every other catalog is found through a catalog that
  references it, and every catalog carries the current kernel, so sharing any catalog also shares
  the kernel.
- The catalog's kappa (SHA-256 of its serialized pin) is the reference other catalogs use for it.
- Unknown fields are refused. A pin cannot name relays, mirrors or URLs.

## Carriers are peers (REQ-STREAM-VISIBILITY, VE-83)

The manifest's relays name jsdelivr, raw.githubusercontent.com and github.io. Under the engine's
rules, no gateway carries Verdant content. Shards come from the catalog's own subscribers over the
VE-83 have/want/shard exchange (WebRTC data channels, RFC 8831/8832). Pages serves the app only
once, to bootstrap. ntfy.sh and public STUN/TURN are providers too: signaling and NAT traversal
come from Verdant participants listed in the kernel, and no single one of them is required.

## Kernel kappa per release (VE-84, VE-85)

The manifest's engine kappa (`fe3f010a…`, 917172 bytes) is from before the kernel/service split.
The kernel is now the keyless kernel capsule (below 819200 bytes), with the Verdant Observer as its
only maintainer. For each release, read the current kappa from `releaseKappaHex` in
`stitch/<version>/frame-pin.json` beside the page; it changes with each deploy. At d9a17ac it was
`7d74617a95cbe2186817231680532ec18438ad956f08a608ac9a80726f7c1e91`. A catalog pin carrying any
other kernel is refused.

The Studio catalog pin passes `CatalogPin::check` against that kernel. It does not appear here by
kappa: it references this history, so its kappa changes with every commit to this file.
