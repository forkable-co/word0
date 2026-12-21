# Security policy

word0 handles multi-tenant data for NGOs, so we take security seriously —
tenant isolation (Postgres Row-Level Security), careful authentication, and
in-tenant authorization are structural requirements, not features.

## Reporting a vulnerability

**Please do not open a public issue for a security vulnerability.**

Report it privately through GitHub's **Report a vulnerability** button under the
repository's **Security** tab (Security Advisories → private vulnerability
reporting). That keeps the report confidential while we work on a fix.

> Maintainers: enable *Settings → Security → Private vulnerability reporting* so
> this channel is available. If you prefer an email contact instead, add it here:
> `<SECURITY CONTACT — set a dedicated address>`.

When reporting, please include:

- what the issue is and its impact (e.g. cross-tenant read, auth bypass,
  privilege escalation);
- steps to reproduce, affected version/commit, and any proof-of-concept;
- whether it's already public.

## What to expect

- We'll acknowledge the report and assess it.
- We'll keep you updated on the fix and coordinate a disclosure timeline.
- With your consent, we're glad to credit you once a fix ships.

## Scope

word0 is under active development and **not yet hardened for production**. Please
report issues anyway — but note that some hardening (e.g. a persistent session
store) is known work in progress, tracked in the issues.
