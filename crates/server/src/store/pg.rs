//! Postgres-backed [`DocumentStore`]: the `documents` rows that have always held
//! documents, tenant-scoped by RLS through `zero_tenant::begin_tenant` (so the
//! store enforces tenant isolation exactly as the inline queries did).

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{DocBody, DocSummary, DocumentStore, StoredDoc, Written};
use crate::error::Result;

/// Documents stored as `bytea` rows in Postgres.
pub struct PgStore {
    pool: PgPool,
}

impl PgStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn to_summary(r: &sqlx::postgres::PgRow) -> DocSummary {
    DocSummary {
        id: r.get("id"),
        title: r.get("title"),
        format: r.get("format"),
        byte_len: r.get("byte_len"),
        word_count: r.get("word_count"),
        created_at: r.get("created_at"),
        version: r.get("version"),
        file0_id: r.get("file0_id"),
    }
}

#[async_trait]
impl DocumentStore for PgStore {
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredDoc>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query("select title, format, bytes, version, file0_id from documents where id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(row.map(|r| StoredDoc {
            title: r.get("title"),
            format: r.get("format"),
            bytes: r.get("bytes"),
            version: r.get("version"),
            file0_id: r.get("file0_id"),
        }))
    }

    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<DocSummary>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query(
            "select id, title, format, byte_len, word_count, created_at::text as created_at, version, file0_id \
             from documents where id = $1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(row.as_ref().map(to_summary))
    }

    async fn list(&self, tenant: Uuid) -> Result<Vec<DocSummary>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let rows = sqlx::query(
            "select id, title, format, byte_len, word_count, created_at::text as created_at, version, file0_id \
             from documents order by created_at desc",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.iter().map(to_summary).collect())
    }

    async fn write(
        &self,
        tenant: Uuid,
        id: Uuid,
        body: DocBody<'_>,
        expected: i64,
    ) -> Result<Written> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        // The guard (`and version = expected`) makes the write optimistic: it
        // persists only if the stored version is still the one the caller based
        // this change on. `version = body.version` stores the engine's version.
        let new_version: Option<i64> = sqlx::query_scalar(
            "update documents set bytes = $1, byte_len = $2, word_count = $3, \
             version = $4, updated_at = now() where id = $5 and version = $6 returning version",
        )
        .bind(body.bytes)
        .bind(body.bytes.len() as i32)
        .bind(body.word_count)
        .bind(body.version)
        .bind(id)
        .bind(expected)
        .fetch_optional(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(match new_version {
            Some(v) => Written::Ok(v),
            None => Written::Conflict,
        })
    }
}
