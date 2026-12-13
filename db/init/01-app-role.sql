-- Runs once on first database init (as the superuser POSTGRES_USER).
--
-- Postgres superusers — including POSTGRES_USER — BYPASS row-level security, so
-- the application must NOT connect as the superuser or tenant isolation is
-- silently void. This creates the NOSUPERUSER role the app connects as; because
-- it is not a superuser, RLS is enforced for it.

create role word0_app with login password 'word0_app' nosuperuser;

-- It runs the migrations and owns the resulting tables; FORCE RLS (set in the
-- migrations) keeps even the owner subject to the policies. A production setup
-- would further split DDL (a migrate role) from DML (a runtime role).
grant all on schema public to word0_app;
grant create on database word0 to word0_app;
