//! What this device believes the sync service has, and the bytes it sends.
//!
//! - Beside each document: `sync_doc.remote_vv`. A row says the service
//!   knows the document, even one that has no operations yet (an empty
//!   version vector), so [`Library::docs_to_register`] lists it once.
//! - Beside each attachment: `asset.uploaded_ms`; beside each tombstone:
//!   its own `uploaded_ms` ([`crate::purge`]).
//! - All of it is a belief: the service may be restored from a backup, or
//!   lose an object. [`Library::adopt_inventory`] replaces it with what the
//!   service lists, in one transaction. Whatever turns out to be missing
//!   there is then simply waiting to be uploaded, like anything new.
//! - An export carries the version it starts from, which the service checks
//!   against its own. A complete history ([`Library::export_history`]) is
//!   checked here first, because the service drops what it covers.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use loro::{ContainerID, ContainerType, ExportMode, LoroDoc, LoroValue, VersionVector};
use rusqlite::{Connection, OptionalExtension, params};

use crate::asset::Variant;
use crate::error::{Result, StoreError};
use crate::events::{LocalChange, LocalChangeKind};
use crate::library::{DocInfo, LocalTx};
use crate::{Library, now_ms, purge};

/// The table name changes of `remote_vv` carry ([`LocalChange::table`]).
const DOC_TABLE: &str = "sync_doc";

/// Operations of a document to upload.
#[derive(Clone, Debug)]
pub struct UploadBatch {
    pub doc_id: String,
    pub bytes: Vec<u8>,
    /// The version the export builds on: the one it was asked to start
    /// from, which may name operations this device has not seen.
    pub start: VersionVector,
    /// The version it brings a document at `start` to.
    pub vv: VersionVector,
}

/// Everything the sync service lists for the account.
#[derive(Clone, Debug, Default)]
pub struct ServiceInventory {
    /// Every live document with the service's version of it.
    pub docs: BTreeMap<String, VersionVector>,
    pub purged_docs: BTreeSet<String>,
    pub purged_books: BTreeSet<String>,
    pub assets: BTreeSet<(String, Variant)>,
    pub purged_assets: BTreeSet<String>,
}

/// What [`Library::adopt_inventory`] had to correct.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corrected {
    pub docs: usize,
    pub assets: usize,
    pub purges: usize,
}

impl Library {
    /// The updates the sync service does not have yet, as far as this device
    /// knows ([`Library::remote_vv`]); see [`Library::export_since`].
    pub fn export_for_upload(&self, doc_id: &str) -> Result<Option<UploadBatch>> {
        self.export_since(doc_id, &self.remote_vv(doc_id)?)
    }

    /// Every operation of a document that `start` does not cover, exported
    /// from the document (not from rows: compaction may have folded them
    /// into the snapshot). Makes everything durable on disk first, and
    /// raises the device watermark, because these bytes are about to leave
    /// the device. `None` when `start` covers the document, or it belongs to
    /// a book kept on this device.
    pub fn export_since(&self, doc_id: &str, start: &VersionVector) -> Result<Option<UploadBatch>> {
        if self.is_local_doc(doc_id)? {
            return Ok(None);
        }
        self.sync_to_disk()?;
        let from = start.clone();
        let export = move |doc: &LoroDoc| -> Result<Option<(Vec<u8>, VersionVector)>> {
            let vv = doc.oplog_vv();
            if crate::vv::covers(&from, &vv) {
                return Ok(None);
            }
            Ok(Some((doc.export(ExportMode::updates(&from))?, vv)))
        };
        let exported = match self.open_handle(doc_id) {
            Some(h) => h.read(export)??,
            None => export(&self.load_copy(doc_id)?)?,
        };
        Ok(exported.map(|(bytes, vv)| UploadBatch {
            doc_id: doc_id.into(),
            bytes,
            start: start.clone(),
            vv,
        }))
    }

    /// The complete history of a document as one update from nothing (never
    /// a shallow snapshot), checked: an empty document that imports it has
    /// the version and the content of the stored one. A failed check is
    /// [`StoreError::IncompleteExport`]. Exported from a copy, so a document
    /// open in an editor is not held up. `None` when no operation is stored,
    /// or the document belongs to a book kept on this device.
    pub fn export_history(&self, doc_id: &str) -> Result<Option<UploadBatch>> {
        if self.is_local_doc(doc_id)? || self.head(doc_id)?.is_none() {
            return Ok(None);
        }
        self.sync_to_disk()?;
        let doc = self.load_copy(doc_id)?;
        let bytes = doc.export(ExportMode::all_updates())?;
        let copy = self.inner.new_doc();
        let status = copy.import(&bytes)?;
        if status.pending.is_some() || !same_document(&copy, &doc) {
            return Err(StoreError::IncompleteExport(doc_id.into()));
        }
        Ok(Some(UploadBatch {
            doc_id: doc_id.into(),
            bytes,
            start: VersionVector::default(),
            vv: doc.oplog_vv(),
        }))
    }

    /// Documents the sync service has not heard of and no upload will tell
    /// it about, because no operation of theirs is stored. Once it knows
    /// one, [`Library::mark_uploaded`] with an empty version says so. The
    /// ones of books kept on this device are left out.
    pub fn docs_to_register(&self) -> Result<Vec<DocInfo>> {
        self.local_read(|conn| {
            Ok(conn
                .prepare_cached(
                    "SELECT doc_id, kind, book_id FROM loro_doc
                     WHERE doc_id NOT IN (SELECT doc_id FROM loro_head)
                       AND doc_id NOT IN (SELECT doc_id FROM sync_doc)
                       AND (book_id IS NULL OR book_id NOT IN (SELECT book_id FROM local_book))
                     ORDER BY doc_id",
                )?
                .query_map([], |r| {
                    Ok(DocInfo {
                        doc_id: r.get(0)?,
                        kind: r.get(1)?,
                        book_id: r.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The sync service has exactly `vv` of a document, whatever was
    /// believed before ([`Library::mark_uploaded`] only ever adds).
    pub fn set_remote_vv(&self, doc_id: &str, vv: &VersionVector) -> Result<()> {
        self.local_write(|tx| {
            store_remote_vv(tx, doc_id, vv)?;
            tx.changed(LocalChange::new(DOC_TABLE, doc_id, LocalChangeKind::Update));
            Ok(())
        })
    }

    /// The sync service does not have a variant's bytes after all. False
    /// when it was not believed to.
    pub fn forget_asset_upload(&self, asset_id: &str, variant: Variant) -> Result<bool> {
        self.local_write(|tx| {
            let n = tx.execute(
                "UPDATE asset SET uploaded_ms = NULL
                 WHERE asset_id = ?1 AND variant = ?2 AND uploaded_ms IS NOT NULL",
                params![asset_id, variant.as_str()],
            )?;
            if n > 0 {
                tx.changed(LocalChange::new("asset", asset_id, LocalChangeKind::Update));
            }
            Ok(n > 0)
        })
    }

    /// Believe exactly what the sync service lists, of every document,
    /// attachment and tombstone, in one transaction; only what differs is
    /// written, so running it as an audit costs little. An empty inventory
    /// forgets everything. Nothing may be uploaded between listing the
    /// inventory and this. What the service has and this device does not is
    /// not looked at: that is for the feed.
    pub fn adopt_inventory(&self, inventory: &ServiceInventory) -> Result<Corrected> {
        self.local_write(|tx| {
            Ok(Corrected {
                docs: adopt_docs(tx, &inventory.docs)?,
                assets: adopt_assets(tx, &inventory.assets)?,
                purges: adopt_purges(tx, inventory)?,
            })
        })
    }
}

fn store_remote_vv(conn: &Connection, doc_id: &str, vv: &VersionVector) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO sync_doc (doc_id, remote_vv, updated_ms) VALUES (?1, ?2, ?3)
         ON CONFLICT (doc_id) DO UPDATE SET remote_vv = excluded.remote_vv,
           updated_ms = excluded.updated_ms",
    )?
    .execute(params![doc_id, vv.encode(), now_ms()])?;
    Ok(())
}

fn adopt_docs(tx: &mut LocalTx<'_>, docs: &BTreeMap<String, VersionVector>) -> Result<usize> {
    let believed: BTreeMap<String, Vec<u8>> = tx
        .prepare("SELECT doc_id, remote_vv FROM sync_doc")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut changed = Vec::new();
    for doc_id in believed.keys().filter(|d| !docs.contains_key(*d)) {
        tx.prepare_cached("DELETE FROM sync_doc WHERE doc_id = ?1")?
            .execute([doc_id])?;
        changed.push((doc_id, LocalChangeKind::Delete));
    }
    for (doc_id, vv) in docs {
        match believed.get(doc_id) {
            // Whatever cannot be read is replaced.
            Some(old) if VersionVector::decode(old).is_ok_and(|old| old == *vv) => continue,
            Some(_) => {}
            None => {
                let stored = tx
                    .prepare_cached("SELECT 1 FROM loro_doc WHERE doc_id = ?1")?
                    .query_row([doc_id], |_| Ok(()))
                    .optional()?;
                if stored.is_none() {
                    continue;
                }
            }
        }
        store_remote_vv(tx, doc_id, vv)?;
        changed.push((doc_id, LocalChangeKind::Update));
    }
    let n = changed.len();
    for (doc_id, kind) in changed {
        tx.changed(LocalChange::new(DOC_TABLE, doc_id, kind));
    }
    Ok(n)
}

fn adopt_assets(tx: &mut LocalTx<'_>, held: &BTreeSet<(String, Variant)>) -> Result<usize> {
    let rows: Vec<(String, String, bool)> = tx
        .prepare("SELECT asset_id, variant, uploaded_ms IS NOT NULL FROM asset")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut n = 0;
    for (asset_id, variant, believed) in rows {
        let Some(parsed) = Variant::parse(&variant) else {
            return Err(StoreError::invalid("asset variant", variant));
        };
        let key = (asset_id, parsed);
        let holds = held.contains(&key);
        if holds == believed {
            continue;
        }
        let asset_id = key.0;
        tx.prepare_cached(
            "UPDATE asset SET uploaded_ms = ?3 WHERE asset_id = ?1 AND variant = ?2",
        )?
        .execute(params![asset_id, variant, holds.then(now_ms)])?;
        tx.changed(LocalChange::new("asset", asset_id, LocalChangeKind::Update));
        n += 1;
    }
    Ok(n)
}

fn adopt_purges(tx: &mut LocalTx<'_>, inventory: &ServiceInventory) -> Result<usize> {
    let mut n = 0;
    for (table, key, held) in [
        (purge::BOOK_TABLE, "book_id", &inventory.purged_books),
        (purge::TABLE, "doc_id", &inventory.purged_docs),
        (purge::ASSET_TABLE, "asset_id", &inventory.purged_assets),
    ] {
        let rows: Vec<(String, bool)> = tx
            .prepare(&format!(
                "SELECT {key}, uploaded_ms IS NOT NULL FROM {table}"
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, believed) in rows {
            let holds = held.contains(&id);
            if holds == believed {
                continue;
            }
            tx.prepare_cached(&format!(
                "UPDATE {table} SET uploaded_ms = ?2 WHERE {key} = ?1"
            ))?
            .execute(params![id, holds.then(now_ms)])?;
            tx.changed(LocalChange::new(table, id, LocalChangeKind::Update));
            n += 1;
        }
    }
    Ok(n)
}

/// Whether two documents hold the same operations and show the same
/// content, the marks of their texts included.
///
/// Only the content: a root container that was asked for and never written
/// to is no operation, so an export leaves it out while a snapshot keeps it
/// (the table of embeds of a page that never had one), and an empty
/// container reads with its id in one copy and without it in another.
fn same_document(a: &LoroDoc, b: &LoroDoc) -> bool {
    if a.oplog_vv() != b.oplog_vv()
        || a.state_frontiers() != b.state_frontiers()
        || written(a.get_deep_value()) != written(b.get_deep_value())
    {
        return false;
    }
    // Marks are not part of a value.
    let mut texts = HashSet::new();
    collect_texts(&a.get_deep_value_with_id(), &mut texts);
    collect_texts(&b.get_deep_value_with_id(), &mut texts);
    texts
        .into_iter()
        .all(|id| a.get_text(id.clone()).to_delta() == b.get_text(id).to_delta())
}

/// The value of a document without the root containers that hold nothing.
fn written(value: LoroValue) -> BTreeMap<String, LoroValue> {
    let LoroValue::Map(roots) = value else {
        return BTreeMap::new();
    };
    roots
        .iter()
        .filter(|(_, value)| match value {
            LoroValue::Map(map) => !map.is_empty(),
            LoroValue::List(list) => !list.is_empty(),
            LoroValue::String(text) => !text.is_empty(),
            _ => true,
        })
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect()
}

/// The ids of every text container in a value read with ids.
fn collect_texts(value: &LoroValue, out: &mut HashSet<ContainerID>) {
    match value {
        LoroValue::Map(map) => {
            if let Some(LoroValue::String(id)) = map.get("cid")
                && let Ok(id) = ContainerID::try_from(id.as_str())
                && id.container_type() == ContainerType::Text
            {
                out.insert(id);
            }
            for v in map.values() {
                collect_texts(v, out);
            }
        }
        LoroValue::List(list) => {
            for v in list.iter() {
                collect_texts(v, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_differs_by_its_marks_too() {
        let doc = |bold: bool| {
            let doc = LoroDoc::new();
            doc.config_text_style(loro::StyleConfigMap::default_rich_text_config());
            doc.set_peer_id(1).unwrap();
            let list = doc.get_list("list");
            let text = list.insert_container(0, loro::LoroText::new()).unwrap();
            text.insert(0, "海风").unwrap();
            text.mark(0..2, if bold { "bold" } else { "italic" }, true)
                .unwrap();
            doc.commit();
            doc
        };
        let (a, b) = (doc(true), doc(false));
        assert_eq!(a.oplog_vv(), b.oplog_vv());
        assert_eq!(a.get_deep_value(), b.get_deep_value());
        assert!(same_document(&a, &a.fork()));
        assert!(!same_document(&a, &b));
    }
}
