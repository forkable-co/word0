//! word0's ReBAC schema + the Postgres-backed tuple store.
//!
//! The schema (object types, which relations grant which permission, how
//! permissions inherit) is app policy, so it lives here, not in `0-libs`
//! (0-contrib core rules 8–9). The generic walk is `zero_authz::Engine`.
//!
//! Evaluation strategy: load the tenant's tuples (RLS-scoped by the transaction)
//! into an in-memory `MemStore`, then evaluate synchronously — the `TupleStore`
//! trait is synchronous, and a tenant's grant set is small. Build the engine once
//! per request and reuse it for every check in that request.

use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;
use zero_authz::{AttrLookup, Engine, MemStore, ObjectRef, Policy, Rule, Tuple};

use crate::error::Result;

/// Object types in word0's authz graph.
pub const DOCUMENT: &str = "document";
pub const FOLDER: &str = "folder";

/// Permissions.
pub const VIEW: &str = "view";
pub const EDIT: &str = "edit";
pub const MANAGE: &str = "manage";

/// The inheritance edge: a document/folder `parent@folder`.
pub const PARENT: &str = "parent";

/// Relations that may be granted directly to a user.
pub const GRANTABLE: [&str; 3] = ["viewer", "editor", "owner"];

/// word0's permission schema. A viewer can view; an editor can view+edit; an
/// owner can additionally manage (share). Documents and folders inherit from a
/// parent folder. Unknown `(type, perm)` pairs deny (fail-closed).
pub struct WordPolicy;

impl Policy for WordPolicy {
    fn rule(&self, typ: &str, perm: &str, _attrs: &dyn AttrLookup) -> Rule {
        match (typ, perm) {
            (DOCUMENT, VIEW) | (FOLDER, VIEW) => {
                Rule::new(&["owner", "editor", "viewer"], &[(PARENT, VIEW)])
            }
            (DOCUMENT, EDIT) | (FOLDER, EDIT) => Rule::new(&["owner", "editor"], &[(PARENT, EDIT)]),
            (DOCUMENT, MANAGE) | (FOLDER, MANAGE) => Rule::new(&["owner"], &[(PARENT, MANAGE)]),
            _ => Rule::deny(),
        }
    }
}

/// Load the tenant's relationship tuples (RLS-scoped by `tx`) into an engine for
/// synchronous permission checks.
pub async fn load_engine(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
) -> Result<Engine<MemStore, WordPolicy>> {
    let rows = sqlx::query(
        "select object_type, object_id, relation, subject_type, subject_id from relationships",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut tuples = Vec::with_capacity(rows.len());
    for r in &rows {
        let object = ObjectRef::new(
            r.get::<String, _>("object_type"),
            r.get::<Uuid, _>("object_id"),
        );
        let relation: String = r.get("relation");
        let subject_type: String = r.get("subject_type");
        let subject_id: Uuid = r.get("subject_id");
        if subject_type == "user" {
            tuples.push(Tuple::user(tenant, object, &relation, subject_id));
        } else {
            tuples.push(Tuple::object(
                tenant,
                object,
                &relation,
                ObjectRef::new(subject_type, subject_id),
            ));
        }
    }
    Ok(Engine::new(MemStore::with(tuples), WordPolicy))
}

/// Grant a direct user relation on an object (idempotent).
pub async fn grant_user(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    object_type: &str,
    object_id: Uuid,
    relation: &str,
    user: Uuid,
) -> Result<()> {
    sqlx::query(
        "insert into relationships \
         (tenant_id, object_type, object_id, relation, subject_type, subject_id) \
         values ($1, $2, $3, $4, 'user', $5) on conflict do nothing",
    )
    .bind(tenant)
    .bind(object_type)
    .bind(object_id)
    .bind(relation)
    .bind(user)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Revoke a direct user relation from an object.
pub async fn revoke_user(
    tx: &mut Transaction<'_, Postgres>,
    object_type: &str,
    object_id: Uuid,
    relation: &str,
    user: Uuid,
) -> Result<()> {
    sqlx::query(
        "delete from relationships where object_type = $1 and object_id = $2 \
         and relation = $3 and subject_type = 'user' and subject_id = $4",
    )
    .bind(object_type)
    .bind(object_id)
    .bind(relation)
    .bind(user)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zero_authz::{Engine, MemStore, ObjectRef, Tuple};

    // A document inherits `view` from the folder it hangs under: granting a user
    // `viewer` on the folder lets them view the document, but not edit it, and a
    // stranger gets nothing. Exercises the `via` inheritance edge, not a constant.
    #[test]
    fn viewer_on_folder_can_view_child_document_only() {
        let tenant = Uuid::new_v4();
        let alice = Uuid::new_v4();
        let stranger = Uuid::new_v4();
        let folder = ObjectRef::new(FOLDER, Uuid::new_v4());
        let doc = ObjectRef::new(DOCUMENT, Uuid::new_v4());

        let store = MemStore::with(vec![
            Tuple::object(tenant, doc.clone(), PARENT, folder.clone()),
            Tuple::user(tenant, folder, "viewer", alice),
        ]);
        let engine = Engine::new(store, WordPolicy);

        assert!(
            engine.check(tenant, alice, VIEW, &doc),
            "viewer inherits view"
        );
        assert!(
            !engine.check(tenant, alice, EDIT, &doc),
            "viewer cannot edit"
        );
        assert!(
            !engine.check(tenant, stranger, VIEW, &doc),
            "stranger sees nothing"
        );
    }

    // An owner can manage (share); an editor cannot.
    #[test]
    fn only_owner_manages() {
        let tenant = Uuid::new_v4();
        let owner = Uuid::new_v4();
        let editor = Uuid::new_v4();
        let doc = ObjectRef::new(DOCUMENT, Uuid::new_v4());
        let store = MemStore::with(vec![
            Tuple::user(tenant, doc.clone(), "owner", owner),
            Tuple::user(tenant, doc.clone(), "editor", editor),
        ]);
        let engine = Engine::new(store, WordPolicy);

        assert!(engine.check(tenant, owner, MANAGE, &doc));
        assert!(engine.check(tenant, editor, EDIT, &doc));
        assert!(
            !engine.check(tenant, editor, MANAGE, &doc),
            "editor cannot share"
        );
    }
}
