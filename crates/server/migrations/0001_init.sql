-- Core tenancy + identity schema with Postgres row-level security (RLS).
--
-- Tenant isolation is enforced in the database, not just the application: every
-- tenant-scoped table carries `tenant_id` and an RLS policy keyed on the
-- transaction-local `app.tenant_id`, set per request by `zero_tenant::begin_tenant`.
-- A missing or wrong setting yields zero rows (fail-closed). The app connects as
-- a NOSUPERUSER role (see `db/init/01-app-role.sql`) so RLS is never bypassed.
-- Mirrors the forkable/plan0 reference schema.

create table tenants (
    id         uuid primary key default gen_random_uuid(),
    slug       text not null unique,
    name       text not null,
    created_at timestamptz not null default now()
);

create table users (
    id            uuid primary key default gen_random_uuid(),
    email         text not null unique,
    display_name  text not null,
    password_hash text,
    created_at    timestamptz not null default now()
);

-- A user's membership of a tenant with a coarse role. Fine-grained per-document
-- access is handled by the ReBAC authorizer (see src/authz.rs), not this column.
create table memberships (
    tenant_id  uuid not null references tenants (id) on delete cascade,
    user_id    uuid not null references users (id) on delete cascade,
    role       text not null default 'member',
    created_at timestamptz not null default now(),
    primary key (tenant_id, user_id)
);

-- Enable RLS. FORCE also subjects the table owner (the migration/app role) to
-- the policies, so isolation holds even though that role owns the tables.
alter table memberships enable row level security;
alter table memberships force row level security;

-- `nullif(..., '')` makes an unset *or* empty setting resolve to NULL, so the
-- predicate yields zero rows (fail-closed) instead of a cast error.
create policy memberships_tenant_isolation on memberships
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
