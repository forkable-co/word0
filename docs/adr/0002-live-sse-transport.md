# ADR 0002 — Live editing transport: SSE patch channel over the warm session

- **Status:** Proposed
- **Date:** 2026-12-23
- **Deciders:** word0 maintainers (shared model lifted from grid0 ADR 0005/0006 via 0-libs `zero-live`)
- **Context tags:** collaboration, live-editing, sync, tenancy

## Context

word0 already runs the *read-model* half of live editing: a warm per-`(tenant,
document)` engine session (`crate::live`, `routes::live`) with write-behind flush,
lifted to the shared `zero_live` crate (0-libs, PR #121). What it lacked was a
*transport*: when one client wrote, other clients watching the same document
learned nothing until they re-opened by hand — "two editors share one caret", no
propagation.

grid0 solved the same problem first (ADR 0005 Phase 2) with a Server-Sent Events
patch channel layered over the identical warm session, and the broadcast plumbing
was lifted to `zero_live::LiveChannels<P>` so both apps converge. This ADR adopts
that transport in word0.

Alternatives weighed and deferred:

- **CRDT over a sync server** (Yjs/Automerge/Loro) — the local-first end state, but
  it replaces the server-authoritative model wholesale and needs a mergeable
  replica, not the instant-*mirror* the wasm engine is today. Gated on real
  divergent/offline-collab demand; tracked separately.
- **OT over the current LWW order** — only if concurrent-edit conflicts bite
  (same deferral as grid0).

## Decision

Add a `view`-gated SSE stream and broadcast on write, reusing `zero_live`:

- **`crate::live`** specialises `LiveChannels = zero_live::LiveChannels<Patch>` and
  a `Patch { version: i64 }`. The subscription key is `(tenant_id, document_id)`,
  so a patch never crosses a tenant boundary.
- **`routes::live::run_on_session`** — on a write that actually mutated the
  document, after bumping the in-memory version and scheduling the write-behind
  flush, publishes `Patch { version }` to the channel. Best-effort: no watchers is
  a no-op.
- **`GET /v1/documents/{id}/session/events`** — a `view`-gated SSE stream (404 hides
  a non-viewable document, mirroring `open`/`run`). Each `version` event carries the
  version a writer reached; a `resync` event means the watcher lagged past the
  broadcast buffer and should re-read from scratch. Keep-alive every 15s.
- **Web client** — one `EventSource` per open document. On a `version`/`resync`
  event whose version is ahead of what it holds, it debounces (300ms) then re-opens
  the session — refreshing text/counts/version, which re-fetches the page images
  (keyed by content fingerprint) — and re-seeds the client wasm engine from the
  peer's new bytes. The writer's own edit echoes back as a version-equal patch and
  is ignored.

The version carried is the **in-memory** version (what the client sees at once);
write-behind persists it to Postgres shortly after. `expected_version` on
`…/session/run` stays a **gate** here (word0's existing optimistic-concurrency
behaviour): a racing writer gets a 409 and resyncs via the stream, rather than the
hint/total-order model grid0 adopted for multi-writer. Relaxing it to a hint is a
deliberate follow-up, not silently changed here.

## Consequences

- **Honest scope.** This propagates *changes to viewers/other clients* (they
  re-fetch pages), **not** conflict-free multi-caret editing: word0 still shares one
  warm session (hence one caret) per document. A second active editor is workable
  but coarse — it is an instant mirror with live refresh, not Google-Docs merge.
- **Single-node, like grid0 (ADR 0006).** Warm sessions *and* the broadcast channel
  are per-process; a multi-replica deployment needs hash-by-document-id edge
  affinity so all writers/watchers of a document land on one node. Out of scope for
  this repo (ingress concern); noted so it is not assumed to work across replicas.
- **No new persistence, no migration.** The channel is in-memory; the store seam and
  RLS are untouched. The render cache is keyed by content fingerprint, so a watcher
  re-fetch naturally gets fresh page images without explicit invalidation.
- **No 0-libs bump.** `zero_live::LiveChannels` is already present at word0's pinned
  rev (`398034e`).
