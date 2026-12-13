# word0

A multi-user, multi-tenant web word processor: **WordCraft's headless document
engine driven server-side on the forkable platform** (Axum + Postgres with
row-level-security tenant isolation). A fork-in-progress of the WordCraft desktop
app — the egui GUI is not carried over; the editing surface is being rebuilt as a
React SPA.

## Status — Phase 1 backend skeleton

- **Axum server** (`crates/server`, bin `word0-server`): config from env,
  embedded migrations run on startup.
- **Multi-tenancy via Postgres RLS** (`zero-tenant`): every tenant table carries
  `tenant_id` + an RLS policy keyed on `app.tenant_id`; the server connects as a
  NOSUPERUSER role so RLS is never bypassed. Proven by the mandatory tenant-
  isolation integration test (`crates/server/tests/it/main.rs`).
- **Documents resource** (`/v1/documents`): stores a document's original bytes
  (round-tripped through the WordCraft engine) + engine-derived metadata, scoped
  to the active tenant via `begin_tenant`.
- **Authz schema** (`zero-authz`): the document/folder ReBAC policy with parent
  inheritance (`src/authz.rs`), unit-tested with the in-memory store.
- **Engine proof** (`/v1/convert`): raw `.docx` in → JSON summary + write/re-read
  round-trip, carried over from the Phase-0 spike.
- **Shared error contract** (`zero-http::AppError`).

## Routes

| Method | Path | Notes |
|--------|------|-------|
| `GET`  | `/health` | liveness |
| `POST` | `/v1/convert` | stateless engine proof; body = `.docx` bytes |
| `POST` | `/v1/documents` | create; body = `.docx` bytes; tenant from `X-Tenant-Id` (interim) |
| `GET`  | `/v1/documents` | list the tenant's documents |

## Dev quickstart

```sh
docker compose up -d        # Postgres 18 on localhost:5432 (+ NOSUPERUSER role)
cp .env.example .env
cargo run -p word0-server   # migrations run on startup; serves on :8099
```

```sh
# the mandatory RLS isolation test (needs the DB up)
DATABASE_URL=postgres://word0_app:word0_app@localhost:5432/word0 \
  cargo test -p word0-server -- --ignored
```

## Not yet wired (next slices)

- `zero-auth` sessions + app signup/login (the `X-Tenant-Id` header is a scaffold,
  **not** the auth model).
- The Postgres-backed `zero-authz` tuple store + grant/revoke routes.
- OpenAPI (utoipa) + generated TypeScript client.
- The React + Vite editing surface (`web/`).
- Real-time collaboration (CRDT/yrs + websockets) — greenfield; deferred.

## Known spike debt (not conformant yet)

0-libs and the WordCraft engine crates are consumed as local **path-deps**
(`Cargo.toml`). The platform requires git deps only from `forkable-co` (0-contrib
`core.md §9`), so before this leaves spike status: pin 0-libs to one git rev, and
vendor/fork the needed engine crates (plus their storytold/craft-libs deps) into
`forkable-co`. Only the byte-oriented engine layer is used today (`doc`, `docx`);
`engine`, `layout`, `render`, `pdf`, `formats` extend the same pattern.

## Licence

MPL-2.0.
