//! Postgres-backed [`DocumentStore`]: the `documents` rows that have always held
//! documents, tenant-scoped by RLS through `zero_tenant::begin_tenant` (so the
//! store enforces tenant isolation exactly as the inline queries did).

use async_trait::async_trait;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use super::{DocSummary, DocumentStore, StoredDoc};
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
    }
}

#[async_trait]
impl DocumentStore for PgStore {
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredDoc>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query("select title, format, bytes, version from documents where id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(row.map(|r| StoredDoc {
            title: r.get("title"),
            format: r.get("format"),
            bytes: r.get("bytes"),
            version: r.get("version"),
        }))
    }

    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<DocSummary>> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, tenant).await?;
        let row = sqlx::query(
            "select id, title, format, byte_len, word_count, created_at::text as created_at, version \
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
            "select id, title, format, byte_len, word_count, created_at::text as created_at, version \
             from documents order by created_at desc",
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(rows.iter().map(to_summary).collect())
    }
}
