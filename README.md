# word0

A multi-user, multi-tenant web word processor: **WordCraft's headless document
engine driven server-side on the forkable platform** (Axum + Postgres with
row-level-security tenant isolation). A fork-in-progress of the WordCraft desktop
app — the egui GUI is not carried over; the editing surface is being rebuilt as a
React SPA.

## Status — Phase 1 backend

- **Axum server** (`crates/server`, bin `word0-server`): config from env,
  embedded migrations run on startup.
- **Multi-tenancy via Postgres RLS** (`zero-tenant`): every tenant table carries
  `tenant_id` + an RLS policy keyed on `app.tenant_id`; the server connects as a
  NOSUPERUSER role so RLS is never bypassed. Proven by the mandatory tenant-
  isolation integration test (`crates/server/tests/it/main.rs`).
- **Session auth** (`zero-auth` + tower-sessions): signup/login/logout/me with
  argon2 hashing, a constant-time login verify (`verify_credential`), per-account
  lockout (429 + `Retry-After`), and identical `401` for unknown-user vs
  wrong-password. Login discovers the user's tenant via the membership-self RLS
  policy (`begin_as_user`). The session carries `CurrentUser { user_id, tenant_id }`.
- **Documents resource** (`/v1/documents`): stores a document's original bytes
  (round-tripped through the WordCraft engine) + engine-derived metadata, scoped
  to the caller's session tenant via `begin_tenant`.
- **Per-document sharing** (`zero-authz`): a document is private to its `owner`
  (the creator) until shared. Listing and fetching are filtered by the `view`
  permission; granting/revoking needs `manage`. Tuples live in a tenant-scoped
  `relationships` table; the authorizer loads one tenant's tuples under RLS and
  evaluates the `document`/`folder` policy (parent inheritance) in memory. The
  policy is unit-tested; the tuple table's isolation is integration-tested.
- **Editing via commands** (`zero-command`): every document edit goes through a
  registered, named command run against a headless WordCraft engine `Session` —
  the platform's moat, so one code path serves the (future) UI, CLI and MCP/agent
  surfaces, with one place to gate writes. `GET /v1/commands` lists the word0
  catalog; `POST /v1/documents/{id}/commands` runs one (reads need `view`, writes
  need `edit`) and persists the re-serialized document.
  - `document.get_text` (read), `document.append_paragraph` (write) — convenience.
  - **`engine.execute` (write)** bridges the engine's **entire** command catalog
    via `Session::run` — one door to ~685 commands rather than hand-wrapping each;
    `engine.commands` (read) lists them. `file.*`/`ui.*` are refused (no
    filesystem/window in this path).
- **Engine proof** (`/v1/convert`): raw `.docx` in → JSON summary + write/re-read
  round-trip, carried over from the Phase-0 spike.
- **Optimistic concurrency**: documents carry a monotonic `version`, surfaced on
  every read and command response. A writing command may include
  `expected_version`; if it no longer matches the stored version (a concurrent
  editor wrote in between), the write is rejected with `409 Conflict` rather than
  silently overwriting that edit. A successful write bumps the version and returns
  it. Omitting `expected_version` is an unconditional write (If-Match absent).
- **OpenAPI 3.1 contract** (`utoipa`): the spec is derived from the handler/type
  annotations — one source of truth, served live at `GET /v1/openapi.json` and
  snapshotted to `openapi.json` at the repo root. `word0-server openapi` prints it
  (no database needed), so CI and the TypeScript client generator can consume it.
- **Shared error contract** (`zero-http::AppError`).

## Routes

| Method | Path | Notes |
|--------|------|-------|
| `GET`  | `/health` | liveness |
| `POST` | `/v1/auth/signup` | create org + first user, log in (JSON) |
| `POST` | `/v1/auth/login` | email + password → session cookie (JSON) |
| `POST` | `/v1/auth/logout` | clear the session |
| `GET`  | `/v1/auth/me` | current `{user_id, tenant_id}` or `401` |
| `POST` | `/v1/convert` | stateless engine proof; body = `.docx` bytes |
| `GET`  | `/v1/openapi.json` | the OpenAPI 3.1 contract (derived from the handlers) |
| `POST` | `/v1/documents` | create; body = `.docx` bytes; caller becomes `owner` |
| `GET`  | `/v1/documents` | list documents the caller may `view` |
| `GET`  | `/v1/documents/{id}` | one document's metadata if viewable (else `404`) |
| `POST` | `/v1/documents/{id}/grants` | grant a user a relation; needs `manage` (JSON) |
| `DELETE` | `/v1/documents/{id}/grants` | revoke a user's relation; needs `manage` (JSON) |
| `GET`  | `/v1/commands` | list the editing-command catalog |
| `POST` | `/v1/documents/{id}/commands` | run a command `{command, params, expected_version?}`; writes need `edit`; returns `{version, result}` |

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

## Web UI (`web/`)

A React 19 + Vite + TypeScript SPA: session signup/login, the tenant's document
list and `.docx` upload, then a **WordCraft-style editor** over a live editing
session — a ribbon generated from the engine's own command catalog
(`engine.commands`, grouped by each command's `Tab › Group` location) that runs
formatting and editing commands against the per-document session, and a **rendered
page canvas** (WordCraft's own layout + renderer, one PNG per page via
`/documents/{id}/pages`) that refreshes as edits bump the version. Text and PDF
views remain as alternates. Edits carry the optimistic-concurrency `version` with
409-conflict handling. The API client (`src/api/schema.ts`) is **generated from
`openapi.json`**, so the types are checked against the Rust handlers, not
hand-restated.

The canvas is **directly editable**: clicking hit-tests through the engine
(`DocLayout::hit`) to place the caret, shift-click and drag extend the selection,
and double/triple-click select the word/paragraph; typing and the navigation keys
route to the live session. Each command returns caret/selection geometry in layout
points, which a client overlay draws over the page images (a blinking caret and
per-line highlight rects). Editing is server-authoritative and ordered through one
coalescing queue, so fast typing and drags collapse to a couple of round-trips.

**Dev** (two origins, Vite proxies the API):

```sh
cargo run -p word0-server          # backend on :8099 (DB up, as above)
cd web && pnpm install
pnpm dev                           # open http://localhost:5173/app/ ; proxies /v1 → :8099
# regenerate the client after a contract change:
pnpm gen-api                       # ../openapi.json → src/api/schema.ts
```

**Production** (one origin — `word0-server` serves the built SPA):

```sh
cd web && pnpm build               # emits web/dist (base /app/)
cargo run -p word0-server          # serves the app at http://127.0.0.1:8099/app/
```

The server serves `web/dist` under `/app` (hashed assets from `/app/assets`, any
other `/app` path falls back to `index.html` with 200 so client-side routing
works); `/` redirects to `/app/`. Override the directory with `WEB_DIST`; if it
is absent, `/app` just 404s and the API is unaffected.

## Not yet wired (next slices)

- Membership & invites: adding a second user to an existing tenant and switching
  the active tenant. Until then, a grant to a user is only usable once that user
  is a member acting within the granting tenant, so end-to-end two-user sharing
  can't be driven over HTTP yet (the authz decision itself is unit- and
  integration-tested). Group (`userset`) grants and folders also land here.
- Adopting the platform design system (`@0/ui` / `@0/tokens`): the SPA uses plain
  CSS for now; swapping in the shared components/tokens is a clean follow-up.
- Real-time collaboration (CRDT/yrs + websockets) — greenfield; deferred. This
  slice also absorbs the deferred persistent per-document `Session`.

### Editor UX parity with WordCraft

The ribbon mirrors WordCraft's full tab/group structure and is generated from the
shared engine catalog, so every command is reachable and `engine.execute` can run
it. What the web editor still lacks is the **bespoke interactive UI** WordCraft's
desktop app hand-builds around those commands — the dialogs, docked panes and
in-canvas tools that parameterize a command or make it discoverable. Rebuilt so
far: Font/Paragraph/Link dialogs, the Symbol and Insert-Table pickers, colour
pickers, ribbon choice-dropdowns, the Comments and Navigation panes, Backstage,
Find/Replace, the context menu, and direct canvas editing. The rest, by priority:

- **Tier A — core text editing — ✅ done** (#39–#45, #53). Shipped: a
  formatting-state read (paragraph + character + style at the caret) driving
  dialog pre-fill and ribbon active-state; a Styles pane + Quick-Styles gallery
  with New / Modify / Delete; and the Font (engine catalog, recent fonts, missing-
  font note), Paragraph (pre-filled, with line-and-page-break options), Tabs,
  Borders & Shading, Page Setup (pre-filled), Columns (incl. unequal widths), Line
  Numbers, Hyphenation, Word Count, Go To, and Define New Bullet / Number Format
  dialogs. Backed by non-writing `document.{fonts,styles,wordCount,pageSetup}` reads.
- **Tier B — reviewing & collaboration — ✅ done** (#60–#68, #70–#71).
  Shipped as docked panes: a **Reviewing** pane (toggle tracking/markup, list
  changes, accept/reject per change and all), a **Proofing** pane (spelling/grammar
  with suggestions, ignore, add-to-dictionary — English is embedded, no pack
  needed), an **Accessibility checker** pane (findings ranked by severity, jump &
  one-click fixes), a **Restrict Editing** pane, and **Compare / Combine** (#64):
  the engine's `review.compare`/`review.combine` produce a new tracked-changes
  document (Word's "third document"), with the revised side supplied either by
  picking another of the tenant's documents or by uploading a `.docx` (both
  authz-scoped), over `POST /v1/documents/{id}/compare[/upload]`. Backed by
  non-writing `document.{changes,proofing,accessibility}` reads plus
  `DocCtx::compare_into`. Closed out by the **Alt-Text** pane (#62): a docked pane
  listing the body's drawings with their alt text, to describe each or mark it
  decorative, over the non-writing `document.objects` read + the engine's
  `select.range` → `object.altText`. (Alt text for drawings in headers/footers/
  notes, and for tables, is a Tier-C-adjacent follow-up.)
- **Tier C — graphics & objects** (largest effort, in-canvas; tracked on #81).
  The SPA renders page PNGs with a caret/selection overlay, so Tier C is mostly an
  *interaction + contextual-UI* effort: the object/graphics commands
  (`arrange.*`, `picture.*`, `shape.*`, `object.*`, `equation.*`, `insert.*`)
  already exist and are bridged by `engine.execute`, and the layout already
  hit-tests objects (`DocLayout::object_at → ObjectHit { rect, spin, path, … }`).
  Scoped, foundation first:
  - **C1 (#73)** — in-canvas object selection: geometry read + click-to-select
    overlay (enables C2–C5).
  - **C2 (#74)** — move / resize / rotate handles on the selected object.
  - **C3 (#75)** — Picture Format contextual tab (crop, adjust, styles, reset/change).
  - **C4 (#76)** — Shape / Text-Box Format tab (fill, outline, effects, text).
  - **C5 (#77)** — Arrange group (position, wrap, order, align, group, rotate, selection pane).
  - **C6 (#78)** — insert pictures, shapes, icons, text boxes, WordArt.
  - **C7 (#79)** — on-canvas equation editing (Equation tab).
  - **C8 (#80)** — SmartArt, Charts & content-control interaction.
- **Tier D — References & Mailings** (dialog-heavy; buttons present but inert).
  TOC and its options/styles, Captions, Cross-reference, Index, Source Manager,
  Footnote/Endnote options; and the full mail-merge dialog suite.
- **Tier E — UX niceties.** Mini toolbar over a selection, keytips (Alt-nav), a
  command-search palette, the Quick Access Toolbar, an undo-history dropdown,
  draggable rulers (decorative today), IME/composition input on the canvas, and
  Read Mode.

Deliberately out of scope for a server-driven web app: native OS open/save
dialogs and file browser, multi-window management, printer spooling (print
*preview* is reusable), system-clipboard image paste, local font/dictionary
download, and auto-update.

## Platform findings (0-libs, worth an upstream fix)

- **Session store vs sqlx 0.9:** 0-libs pins sqlx 0.9, but the tower-sessions
  Postgres store is built against sqlx 0.8, so word0 uses the **in-memory session
  store** for now (sessions are per-process, lost on restart). A sqlx-0.9 session
  store — ideally one provided by 0-libs — is needed before horizontal scaling.
- **`zero-auth` `session` feature vs Axum 0.8:** that feature pins tower-sessions
  0.13 (axum-core 0.4 / Axum 0.7), whose `Session` can't be an Axum-0.8 extractor,
  though the platform mandates Axum 0.8. word0 keeps zero-auth's hash/verify/lockout
  and inlines the ~6-line session read/write against tower-sessions 0.14.

## Known spike debt (not conformant yet)

0-libs and the WordCraft engine crates are consumed as local **path-deps**
(`Cargo.toml`). The platform requires git deps only from `forkable-co` (0-contrib
`core.md §9`), so before this leaves spike status: pin 0-libs to one git rev, and
vendor/fork the needed engine crates (plus their storytold/craft-libs deps) into
`forkable-co`. Only the byte-oriented engine layer is used today (`doc`, `docx`);
`engine`, `layout`, `render`, `pdf`, `formats` extend the same pattern.

## Licence

MPL-2.0.
