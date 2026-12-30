<p align="center">
  <img src=".github/banner.svg" alt="word0 — word processor" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/word%20processor-2563eb?style=flat-square&labelColor=2563eb" alt="word processor">&nbsp;
  <img src="https://img.shields.io/badge/license-MPL--2.0-2563eb?style=flat-square" alt="MPL-2.0">&nbsp;
  <img src="https://img.shields.io/badge/deploy-self--hosted-16a34a?style=flat-square" alt="self-hosted">&nbsp;
  <img src="https://img.shields.io/badge/stack-Rust%20·%20React%20·%20WASM-475569?style=flat-square" alt="Rust · React · WASM">&nbsp;
  <a href="https://github.com/forkable-co/suite"><img src="https://img.shields.io/badge/%E2%AC%A2%20forkable%20suite-2563eb?style=flat-square&labelColor=0b1020" alt="part of the forkable suite"></a>
</p>

**A multi-tenant, self-hostable web word processor** — the [WordCraft][wordcraft]
document engine driven server-side, with per-tenant isolation, per-document
sharing, and a headless command layer that the UI, CLI and agents all share.

word0 is part of the **0-suite** — a family of FOSS applications for health and
social-sector NGOs, built so an operator can run the whole thing themselves with
no lock-in. Documents are DOCX; your data stays exportable and your deployment
stays yours.

> **Status:** the backend is substantial and tested; the React editing surface is
> under active development. Not yet production-ready — see [Status](#status).

---

## Why

Most collaborative word processors tie your documents to a hosted service. word0
takes a real document engine — WordCraft, an open, byte-oriented DOCX model and
layout/render stack — and drives it **server-side** behind a clean HTTP API, so a
single operator can self-host a multi-user editor that speaks an open format and
isolates every tenant's data at the database level.

## What's inside

- **Tenant isolation at the database.** Every tenant table carries `tenant_id` and
  a Postgres Row-Level-Security policy; the app connects as a NOSUPERUSER role so
  RLS is never bypassed. A mandatory integration test proves data written under one
  tenant is invisible to another through the real query paths.
- **Authentication done carefully** (`zero-auth`): argon2 hashing, a constant-time
  login that doesn't reveal whether an account exists, per-account lockout, and
  session auth — no `X-Tenant-Id` header to spoof; the session carries the tenant.
- **Per-document sharing** (`zero-authz`, ReBAC): a document is private to its
  owner until shared; viewing, editing and managing grants are separate
  permissions, evaluated in-tenant with folder inheritance.
- **A headless command layer** (`zero-command`): every edit is a named command run
  against a headless WordCraft `Session`, so one code path serves the UI, the CLI
  and the automation/agent surface — and one place gates writes. `engine.execute`
  bridges the engine's full command catalogue through a single door
  (filesystem/UI commands are refused).
- **Optimistic concurrency** via a monotonic document `version` (If-Match style
  `409 Conflict`), and an **OpenAPI 3.1 contract** derived from the handlers — the
  TypeScript client is generated from it, not hand-written.
- **Pluggable document storage** (`DocumentStore`): local Postgres today, with a
  trait seam for cloud back-ends (see [ADR 0001](docs/adr/0001-document-storage.md)).
- **Multi-format I/O**: a server-side gateway round-trips DOCX, Markdown, plain
  text, RTF, ODT, LaTeX and HTML.
- **Server-side rendering + a WASM hybrid**: pages render to PNG server-side, with
  a WebAssembly build of the engine for instant client-side layout and typing.

## Stack

- **Backend** — Rust: [Axum] + [SQLx] + PostgreSQL with Row-Level Security.
  Shared platform crates (`zero-tenant`, `zero-auth`, `zero-authz`, `zero-command`,
  `zero-http`) come from [forkable-co/0-libs][0-libs].
- **Engine** — the [WordCraft][wordcraft] crates (DOCX codec, document model,
  layout, render), consumed from a pinned fork at
  [forkable-co/wordcraft][wordcraft-fork].
- **Frontend** — React + Vite + TypeScript SPA in [`web/`](web/), with a
  `wasm-bindgen` build of the engine for client-side rendering.

## Quick start

Requires Rust (stable), Docker (for Postgres) and, for the web UI, Node 22 + pnpm 10.

```bash
# 1. Postgres with the NOSUPERUSER app role (created by db/init on first boot)
docker compose up -d

# 2. Backend — runs embedded migrations on startup, serves on :8099
cp .env.example .env            # points at the local app role; RLS enforced
cargo run -p word0-server

# 3. Web UI (separate terminal) — http://localhost:5173/app/
cd web && pnpm install && pnpm dev
```

Tests:

```bash
cargo test                      # unit tests
cargo test -- --ignored         # the RLS integration tier (needs Postgres)
```

## Status

- **Backend:** multi-tenancy + RLS, auth, per-document sharing, the command layer
  and `engine.execute`, optimistic concurrency, the OpenAPI contract, the storage
  seam, the format gateway and server-side rendering are implemented and tested —
  clippy, unit and RLS-integration all run in CI.
- **Frontend:** the React SPA — ribbon, dialogs, panes, direct canvas editing and
  client-side WASM rendering — is in active development and not feature-complete;
  the editor roadmap tracks UI parity with WordCraft tier by tier.
- Not yet hardened for production (e.g. sessions are in-memory pending a shared
  sqlx-0.9 store); APIs may change.

## Architecture notes

- Decision records live in [`docs/adr/`](docs/adr/).
- Mutation logic is callable without a web request (the command layer), so the CLI
  and automation surface reach the same code as the UI.
- `#![forbid(unsafe_code)]` — no `unsafe` in the tree.

## Provenance & licence

word0 builds on **[WordCraft][wordcraft]** by the ArtCraft Team and the WordCraft
contributors, used under its MIT/Apache-2.0 licence via a pinned fork at
[forkable-co/wordcraft][wordcraft-fork]. The egui desktop GUI is not carried over;
word0 drives the engine server-side and rebuilds the editing surface for the web.

word0 itself is licensed under the **[Mozilla Public License 2.0](LICENSE)**.

[wordcraft]: https://github.com/storytold/wordcraft
[wordcraft-fork]: https://github.com/forkable-co/wordcraft
[0-libs]: https://github.com/forkable-co/0-libs
[Axum]: https://github.com/tokio-rs/axum
[SQLx]: https://github.com/launchbadge/sqlx

## Part of the forkable suite

`word0` is one piece of the **[forkable suite](https://github.com/forkable-co/suite)** — a self-hostable alternative to Microsoft&nbsp;365 / Google&nbsp;Workspace, built for NGOs and the social sector. One sign-in (Keycloak), one content plane (file0), your server.

[suite](https://github.com/forkable-co/suite) · [gateway](https://github.com/forkable-co/gateway) · [id0](https://github.com/forkable-co/id0) · [file0](https://github.com/forkable-co/file0) · [grid0](https://github.com/forkable-co/grid0) · [pdf0](https://github.com/forkable-co/pdf0) · [plan0](https://github.com/forkable-co/plan0) · [type0](https://github.com/forkable-co/type0)
