-- Documents: a tenant-scoped resource holding a WordCraft document as its
-- original bytes (e.g. .docx) plus engine-derived metadata. Follows the exact
-- RLS pattern every tenant table uses.
--
-- The document *body* is stored as opaque bytes here (round-tripped through the
-- WordCraft engine). Per-document sharing/privacy is modelled by the ReBAC
-- authorizer over object tuples (src/authz.rs), not by columns on this table;
-- the Postgres-backed tuple store + grant routes land in the authz slice.

create table documents (
    id         uuid primary key default gen_random_uuid(),
    tenant_id  uuid not null references tenants (id) on delete cascade,
    title      text not null,
    format     text not null default 'docx',
    byte_len   integer not null,
    word_count integer not null,
    bytes      bytea not null,
    created_at timestamptz not null default now(),
    updated_at timestamptz not null default now()
);

create index documents_tenant_idx on documents (tenant_id);

alter table documents enable row level security;
alter table documents force row level security;

-- A policy with USING and no WITH CHECK applies USING as the insert/update check
-- too, so a row can only be written with the active tenant's id (fail-closed).
create policy documents_tenant_isolation on documents
    using (tenant_id = nullif(current_setting('app.tenant_id', true), '')::uuid);
