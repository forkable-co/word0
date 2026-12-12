# word0 — Phase-0 spike

Proves the central claim behind forking WordCraft onto the forkable/plan0
platform: **WordCraft's document engine runs server-side, per HTTP request, with
no GUI and no local filesystem.**

## What it does

An Axum server with one real route:

- `GET  /health` → `ok`
- `POST /v1/convert` → body is raw `.docx` bytes. The handler calls
  `wordcraft_docx::read(&bytes)` → walks the `wordcraft_doc` model for text and
  paragraph counts → calls `wordcraft_docx::write()` and re-reads the output to
  prove the write path. Returns JSON.

Each request builds its own `Document` from the uploaded bytes — no shared
mutable state between requests. That is the starting point for the
de-globalising work multi-tenancy needs.

## Verified

```
$ curl -s -X POST --data-binary @control.docx localhost:8099/v1/convert
{"parsed":true,"paragraphs":4,"words":19,"chars":115,
 "text_preview":"The quarterly report is final draft ready for review.\n…",
 "roundtrip_bytes":9503,"roundtrip_ok":true}
```

Garbage input returns a clean `400` JSON error, not a panic.

## Run

```sh
cargo run            # listens on http://127.0.0.1:8099 (override with PORT)
```

## What this is NOT (deliberately out of scope for Phase 0)

- No Postgres / RLS / multi-tenancy, no auth, no `zero-*` platform crates.
- No React frontend (the egui UI is not carried over — it is rebuilt in Phase 2).
- No real-time collaboration (greenfield; deferred).

## Spike shortcut to unwind in Phase 1

`Cargo.toml` **path-deps** directly onto `../wordcraft/crates/{doc,docx}`. The
platform requires git deps only from the `forkable-co` org (0-contrib
`core.md §9`), so Phase 1 vendors/forks the needed engine crates into that org.
Only the byte-oriented layer is used here (`doc`, `docx`); `engine`, `layout`,
`render`, `pdf`, `formats` extend the same pattern.
