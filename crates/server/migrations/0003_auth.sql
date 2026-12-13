-- Authentication support: let a user read their OWN membership rows across
-- tenants (needed at login to discover which tenant to activate), and add the
-- per-account login-lockout table.

-- Replace the strict memberships policy with one that also exposes a user's own
-- rows via app.user_id (set by `begin_as_user` for the pre-tenant login lookup).
-- Tenant-wide member listing still requires app.tenant_id.
drop policy memberships_tenant_isolation on memberships;

create policy memberships_access on memberships
    using (
        tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid
        or user_id = nullif(current_setting('app.user_id', true), '')::uuid
    );

-- Per-account login lockout (zero_auth::lockout). Keyed by the presented
-- identifier (e.g. lower-cased email), so it is deliberately NOT tenant-scoped
-- and carries no RLS — it is consulted before a user is resolved to a tenant.
-- This DDL is zero_auth::lockout::MIGRATION_SQL, embedded here as a migration.
create table if not exists login_attempts (
    account      text primary key,
    failures     integer not null default 0,
    locked_until timestamptz,
    updated_at   timestamptz not null default now()
);
