//! Mandatory tenant-isolation test (0-contrib testing.md §2).
//!
//! Proves tenant-A data is invisible under tenant-B through the real query path,
//! against a real Postgres as the NOSUPERUSER app role. `#[ignore]` so plain
//! `cargo test` passes with no database; run it with:
//!
//! ```sh
//! docker compose up -d
//! DATABASE_URL=postgres://word0_app:word0_app@localhost:5432/word0 \
//!   cargo test -p word0-server -- --ignored
//! ```
//!
//! If this ever passes while connected as a superuser, it proves nothing — a
//! superuser bypasses RLS. The URL must point at the NOSUPERUSER role.

use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use uuid::Uuid;
use zero_tenant::{begin_as_user, begin_tenant};

async fn setup() -> PgPool {
    let url = std::env::var("TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("set DATABASE_URL (NOSUPERUSER role) to run the RLS test");
    let pool = PgPoolOptions::new()
        .max_connections(5)
        .connect(&url)
        .await
        .expect("connect to Postgres");
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .expect("migrate");
    pool
}

async fn new_tenant(pool: &PgPool, label: &str) -> Uuid {
    sqlx::query_scalar("insert into tenants (slug, name) values ($1, $2) returning id")
        .bind(format!("{label}-{}", Uuid::new_v4()))
        .bind(label)
        .fetch_one(pool)
        .await
        .expect("insert tenant")
}

async fn add_document(pool: &PgPool, tenant: Uuid, title: &str) {
    let mut tx = begin_tenant(pool, tenant).await.expect("begin_tenant");
    sqlx::query(
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes) \
         values ($1, $2, 'docx', 3, 1, $3)",
    )
    .bind(tenant)
    .bind(title)
    .bind(&b"abc"[..])
    .execute(&mut *tx)
    .await
    .expect("insert document");
    tx.commit().await.expect("commit");
}

async fn titles_for(pool: &PgPool, tenant: Uuid) -> Vec<String> {
    let mut tx = begin_tenant(pool, tenant).await.expect("begin_tenant");
    // No tenant filter in the SQL — RLS alone decides which rows are visible.
    let rows = sqlx::query("select title from documents")
        .fetch_all(&mut *tx)
        .await
        .expect("select");
    tx.commit().await.expect("commit");
    rows.iter().map(|r| r.get::<String, _>("title")).collect()
}

#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER app role"]
async fn tenant_documents_are_isolated() {
    let pool = setup().await;

    let a = new_tenant(&pool, "tenant-a").await;
    let b = new_tenant(&pool, "tenant-b").await;
    add_document(&pool, a, "A-doc").await;
    add_document(&pool, b, "B-doc").await;

    let a_titles = titles_for(&pool, a).await;
    let b_titles = titles_for(&pool, b).await;

    assert_eq!(
        a_titles,
        vec!["A-doc".to_string()],
        "tenant A sees only its own"
    );
    assert_eq!(
        b_titles,
        vec!["B-doc".to_string()],
        "tenant B sees only its own"
    );
}

#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER app role"]
async fn rls_is_fail_closed_without_a_tenant() {
    let pool = setup().await;
    let a = new_tenant(&pool, "fc").await;
    add_document(&pool, a, "doc").await;

    // A bare pool connection sets no app.tenant_id: the policy must yield zero
    // rows, not everything.
    let count: i64 = sqlx::query_scalar("select count(*) from documents")
        .fetch_one(&pool)
        .await
        .expect("count");
    assert_eq!(count, 0, "no tenant set must expose no rows (fail-closed)");
}

#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER app role"]
async fn cannot_write_another_tenants_id() {
    let pool = setup().await;
    let a = new_tenant(&pool, "wc-a").await;
    let b = new_tenant(&pool, "wc-b").await;

    // Scoped to A, try to write a row stamped for B: the policy's USING doubles
    // as the insert WITH CHECK, so this must be rejected.
    let mut tx = begin_tenant(&pool, a).await.expect("begin_tenant");
    let res = sqlx::query(
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes) \
         values ($1, 'evil', 'docx', 1, 1, $2)",
    )
    .bind(b)
    .bind(&b"x"[..])
    .execute(&mut *tx)
    .await;
    assert!(res.is_err(), "RLS must reject writing another tenant's id");
}

async fn new_user(pool: &PgPool, email: &str) -> Uuid {
    sqlx::query_scalar(
        "insert into users (email, display_name, password_hash) values ($1, $1, 'x') returning id",
    )
    .bind(format!("{email}-{}@t.test", Uuid::new_v4()))
    .fetch_one(pool)
    .await
    .expect("insert user")
}

// Login must resolve a user to their tenant BEFORE any tenant context exists.
// Migration 0003 lets a user read their own membership rows via app.user_id
// (set by begin_as_user), while still hiding other users' memberships. This is
// the exact lookup the login handler does.
#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER app role"]
async fn user_discovers_own_tenant_but_not_others() {
    let pool = setup().await;
    let tenant = new_tenant(&pool, "ms").await;
    let alice = new_user(&pool, "alice").await;
    let bob = new_user(&pool, "bob").await;

    // Alice is a member of the tenant (written under tenant scope); Bob is not.
    let mut tx = begin_tenant(&pool, tenant).await.expect("begin_tenant");
    sqlx::query("insert into memberships (tenant_id, user_id, role) values ($1, $2, 'admin')")
        .bind(tenant)
        .bind(alice)
        .execute(&mut *tx)
        .await
        .expect("insert membership");
    tx.commit().await.expect("commit");

    // The login lookup, as Alice: finds her tenant.
    let mut tx = begin_as_user(&pool, alice).await.expect("begin_as_user");
    let found: Option<Uuid> =
        sqlx::query_scalar("select tenant_id from memberships where user_id = $1")
            .bind(alice)
            .fetch_optional(&mut *tx)
            .await
            .expect("select");
    tx.commit().await.expect("commit");
    assert_eq!(
        found,
        Some(tenant),
        "a user discovers their own tenant at login"
    );

    // As Bob: Alice's membership is invisible, and Bob has none → no tenant.
    let mut tx = begin_as_user(&pool, bob).await.expect("begin_as_user");
    let bob_sees: Vec<Uuid> = sqlx::query_scalar("select tenant_id from memberships")
        .fetch_all(&mut *tx)
        .await
        .expect("select");
    tx.commit().await.expect("commit");
    assert!(
        bob_sees.is_empty(),
        "a user cannot see other users' memberships"
    );
}

// The authz tuple table is a tenant resource: a grant written in one tenant is
// invisible under another, so sharing can never leak across tenants.
#[tokio::test]
#[ignore = "needs Postgres as the NOSUPERUSER app role"]
async fn relationship_grants_are_tenant_isolated() {
    let pool = setup().await;
    let a = new_tenant(&pool, "rel-a").await;
    let b = new_tenant(&pool, "rel-b").await;

    add_grant(&pool, a).await;
    add_grant(&pool, b).await;

    assert_eq!(
        grant_count(&pool, a).await,
        1,
        "tenant A sees only its own grant"
    );
    assert_eq!(
        grant_count(&pool, b).await,
        1,
        "tenant B sees only its own grant"
    );
}

async fn add_grant(pool: &PgPool, tenant: Uuid) {
    let mut tx = begin_tenant(pool, tenant).await.expect("begin_tenant");
    sqlx::query(
        "insert into relationships \
         (tenant_id, object_type, object_id, relation, subject_type, subject_id) \
         values ($1, 'document', $2, 'owner', 'user', $3)",
    )
    .bind(tenant)
    .bind(Uuid::new_v4())
    .bind(Uuid::new_v4())
    .execute(&mut *tx)
    .await
    .expect("insert grant");
    tx.commit().await.expect("commit");
}

async fn grant_count(pool: &PgPool, tenant: Uuid) -> i64 {
    let mut tx = begin_tenant(pool, tenant).await.expect("begin_tenant");
    let n: i64 = sqlx::query_scalar("select count(*) from relationships")
        .fetch_one(&mut *tx)
        .await
        .expect("count");
    tx.commit().await.expect("commit");
    n
}
