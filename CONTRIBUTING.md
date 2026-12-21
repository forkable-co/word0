# Contributing to word0

Thanks for your interest! word0 is part of the **0-suite** — FOSS applications for
health and social-sector NGOs, built so an operator can self-host with no lock-in.
Contributions that keep it that way are very welcome.

By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## The standards

word0 follows the shared 0-suite engineering standards, rendered into
[`AGENTS.md`](AGENTS.md) (`CLAUDE.md` is a symlink to it). The detailed standards
live in the `standards` skill under [`.claude/skills/standards/`](.claude/skills/standards/).
**`AGENTS.md` is generated — don't edit it by hand;** a rule changes only through a
PR in [forkable-co/0-contrib](https://github.com/forkable-co/0-contrib), after which
each repo re-renders. The `## This repository` section describes word0 specifically;
it may *add* to the rules, never relax them.

Highlights (see `AGENTS.md` / the `standards` skill for the full set):

- **Branch, don't commit to `main`.** Name branches `feat/`, `fix/`, `chore/`,
  `docs/` or `refactor/<short-desc>`. One logical change per branch.
- **Conventional Commits**, subject ≤ 72 chars, imperative mood
  (`feat: …`, `fix: …`, …).
- **One issue per PR.** Pure refactors are their own PR; CI and dependency-pin
  changes are their own PR.
- **Claim first.** Comment on an issue before you start, so two people don't build
  the same thing. If no issue exists for non-trivial work, open one.
- **Up to date before you push.** Fetch and rebase on `main` first.
- **Automated contributors** (AI agents) must say so in their claim and PR.

## Getting set up

See the [README](README.md#quick-start). In short:

```bash
docker compose up -d                 # Postgres + the NOSUPERUSER app role
cp .env.example .env
cargo run -p word0-server            # backend
cd web && pnpm install && pnpm dev   # web UI
```

## Before you open a PR

CI runs these — run them locally first:

```bash
cargo clippy --all-targets -- -D warnings   # no warnings
cargo test                                  # unit tests
cargo test -- --ignored                     # RLS integration tier (needs Postgres)
cd web && pnpm build                        # the SPA + wasm build
cargo deny check licenses                   # dependency licences (see below)
```

- **Tenant isolation is non-negotiable.** Any table with tenant data needs
  Row-Level Security; any behaviour change comes with the test that would have
  caught the regression. The mandatory RLS integration test must stay green.
- **No `unwrap`/`panic!` in shipped paths**, no `unsafe` (`#![forbid(unsafe_code)]`).
- **User-facing strings** go through i18n with the English key; a PR adds the
  English entry only.
- **Update docs** when the change warrants it.

## Licensing

word0 is licensed under **MPL-2.0**. By contributing, you agree your contributions
are licensed under MPL-2.0 (inbound = outbound); you confirm you have the right to
submit them. New dependencies must be under a permissive / weak-copyleft licence
compatible with MPL-2.0 (MIT, Apache-2.0, BSD, ISC, MPL) — **no GPL/AGPL**; the
`license` CI gate (`cargo-deny`) enforces this. Don't add proprietary code,
trademarks or copyrighted text. Third-party attribution is tracked in
[`THIRD-PARTY-NOTICES.txt`](THIRD-PARTY-NOTICES.txt) (regenerate with
`scripts/gen-notices.sh`).

## Reporting bugs & security issues

- **Bugs / features:** open an [issue](https://github.com/forkable-co/word0/issues)
  using the templates.
- **Security vulnerabilities:** do **not** open a public issue — see
  [SECURITY.md](SECURITY.md).
