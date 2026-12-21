<!-- One issue per PR. See CONTRIBUTING.md and AGENTS.md for the full standards. -->

## What & why

Closes #

## Checklist

- [ ] Branch is `feat/|fix/|chore/|docs/|refactor/…`; Conventional Commit subject ≤ 72 chars
- [ ] One logical change (pure refactors, CI changes and dependency-pin bumps are their own PRs)
- [ ] `cargo clippy --all-targets -- -D warnings` is clean
- [ ] `cargo test` and `cargo test -- --ignored` (RLS integration) pass
- [ ] `cd web && pnpm build` passes (if the web app changed)
- [ ] Tenant-data changes carry RLS + a regression test that would have caught the bug
- [ ] User-facing strings go through i18n (English key only)
- [ ] Docs/README updated if warranted
- [ ] New dependencies are MPL-compatible (no GPL/AGPL)
- [ ] If you're an automated contributor (AI agent), you've said so
