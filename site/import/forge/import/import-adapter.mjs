// One-time GitHub import adapter for Verdant's browser forge page (tier 2 of import/ADAPTER.md).
// It reads GitHub's REST API, as its OpenAPI description (github/rest-api-description) defines the operations,
// and emits Studio's own records. GitHub is read once and never written. No token is stored: the caller passes
// the credential of the owner's linked GitHub identity for the duration of one run.
//
// Each record becomes one Studio.Import request (VS-310..319):
//   studio\timport\timport\tKIND\tLOGIN\tSEAT\tALIAS\tCOMMIT\tDETAIL
// and its body, which Studio.Import does not judge, is stored beside it as bytes addressed by sha256.

const API = 'https://api.github.com';

// operationId -> path, from the OpenAPI description.
const OPS = {
  'pulls/list': (o, r) => `/repos/${o}/${r}/pulls?state=all&sort=created&direction=asc&per_page=100`,
  'pulls/list-reviews': (o, r, n) => `/repos/${o}/${r}/pulls/${n}/reviews?per_page=100`,
  'pulls/list-review-comments': (o, r, n) => `/repos/${o}/${r}/pulls/${n}/comments?per_page=100`,
  'issues/list-for-repo': (o, r) => `/repos/${o}/${r}/issues?state=all&direction=asc&per_page=100`,
  'issues/list-comments': (o, r, n) => `/repos/${o}/${r}/issues/${n}/comments?per_page=100`,
};

const VERDICT = { APPROVED: 'approve', CHANGES_REQUESTED: 'reject', COMMENTED: 'comment', DISMISSED: 'dismissed' };

async function* pages(url, credential, onWait = () => {}) {
  let next = API + url;
  while (next) {
    const res = await fetch(next, {
      headers: {
        Accept: 'application/vnd.github+json',
        'X-GitHub-Api-Version': '2022-11-28',
        ...(credential ? { Authorization: `Bearer ${credential}` } : {}),
      },
    });
    // A limit, not a refusal: RFC 9110 Retry-After, or GitHub's x-ratelimit-remaining of 0 until x-ratelimit-reset (epoch seconds).
    const retryAfter = Number(res.headers.get('retry-after'));
    const spent = res.headers.get('x-ratelimit-remaining') === '0';
    if ((res.status === 403 || res.status === 429) && (retryAfter || spent)) {
      const after = retryAfter || Math.max(1, Number(res.headers.get('x-ratelimit-reset')) - Date.now() / 1000);
      onWait(new Date(Date.now() + after * 1000));
      await new Promise((ok) => setTimeout(ok, after * 1000));
      continue;
    }
    if (!res.ok) throw new Error(`refused: ${res.status} on ${next}`);
    yield* await res.json();
    // RFC 8288 Link header pagination.
    next = (res.headers.get('link') || '').split(',').map((s) => s.match(/<([^>]+)>;\s*rel="next"/)).find(Boolean)?.[1];
  }
}

async function sha256(text) {
  const d = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text ?? ''));
  return [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

// seats: [{seat, linked: {service, login}, prismId}] from forge/seats.jsonl. A seat whose Prism ID is still
// pending is named prism:<seat> until its holder signs the link (REQ-PRISM-ID-PRIMARY).
function seatOf(seats, login) {
  const s = seats.find((x) => x.linked?.service === 'github' && x.linked.login.toLowerCase() === String(login).toLowerCase());
  if (!s) return 'none';
  return /^prism:/.test(s.prismId) ? s.prismId : 'prism:' + s.seat.split(' ')[0].toLowerCase();
}

const line = (c) => {
  const to = c.line ?? c.original_line;
  const from = c.start_line ?? c.original_start_line ?? to;
  return to == null ? 'none' : `${c.path}#line=${from - 1},${to}`; // RFC 5147 line positions
};

export async function* importRepo({ owner, repo, credential, seats, onWait }) {
  const out = async (rec, request) => ({ rec: { ...rec, bodySha256: rec.body == null ? null : await sha256(rec.body) }, request });
  const req = (kind, login, alias, commit, detail) =>
    ['studio', 'import', 'import', kind, login, seatOf(seats, login), alias, commit, detail].join('\t');

  for await (const p of pages(OPS['pulls/list'](owner, repo), credential, onWait)) {
    const alias = `github:pull/${p.number}`;
    const state = p.merged_at ? 'finalized' : p.state === 'closed' ? 'withdrawn' : 'open';
    yield out({ kind: 'change', alias, title: p.title, body: p.body, by: p.user?.login, at: p.created_at,
      base: p.base.sha, head: p.head.sha, baseRef: p.base.ref, headRef: p.head.ref, state,
      finalizedAt: p.merged_at, finalizedBy: null, finalizedCommit: p.merge_commit_sha }, req('change', p.user?.login, alias, p.head.sha, state));
    for await (const r of pages(OPS['pulls/list-reviews'](owner, repo, p.number), credential, onWait)) {
      const v = VERDICT[r.state] ?? 'comment';
      yield out({ kind: 'verdict', change: alias, id: r.id, by: r.user?.login, commit: r.commit_id, verdict: v,
        at: r.submitted_at, body: r.body }, req('verdict', r.user?.login, alias, r.commit_id, v));
    }
    for await (const c of pages(OPS['pulls/list-review-comments'](owner, repo, p.number), credential, onWait)) {
      const commit = c.commit_id ?? c.original_commit_id;
      yield out({ kind: 'annotation', change: alias, thread: c.pull_request_review_id, id: c.id, by: c.user?.login,
        commit, path: c.path, lines: line(c).split('#')[1] ?? null, outdated: c.line == null, resolved: null,
        replyTo: c.in_reply_to_id ?? null, at: c.created_at, body: c.body }, req('annotation', c.user?.login, alias, commit, line(c)));
    }
    for await (const m of pages(OPS['issues/list-comments'](owner, repo, p.number), credential, onWait)) {
      yield out({ kind: 'message', conversation: alias, id: m.id, by: m.user?.login, at: m.created_at, body: m.body },
        req('message', m.user?.login, alias, 'none', 'none'));
    }
  }
  for await (const i of pages(OPS['issues/list-for-repo'](owner, repo), credential, onWait)) {
    if (i.pull_request) continue; // a pull is imported as a change above
    const alias = `github:issue/${i.number}`;
    yield out({ kind: 'ticket', alias, title: i.title, body: i.body, by: i.user?.login, at: i.created_at,
      state: i.state, closedAt: i.closed_at, labels: (i.labels || []).map((l) => l.name ?? l) },
      req('ticket', i.user?.login, alias, 'none', i.state));
    if (!i.comments) continue;
    for await (const m of pages(OPS['issues/list-comments'](owner, repo, i.number), credential, onWait)) {
      yield out({ kind: 'message', conversation: alias, id: m.id, by: m.user?.login, at: m.created_at, body: m.body },
        req('message', m.user?.login, alias, 'none', 'none'));
    }
  }
}
