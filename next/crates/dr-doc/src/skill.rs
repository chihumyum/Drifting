//! Imported Skills: one library-level document per Skill (`skill:<id>`,
//! `docs/rust-rewrite/skills.md` §3), stored the way my modules are
//! (`module:<id>`, `custom-modules.md` §7): owned by no book, synced with the
//! library, one record replaced whole.
//!
//! The record is `payload.record = {info: {created_at, updated_at,
//! removed_at?}, value: <JSON of the Skill>}`. A change on two devices at once
//! keeps one whole Skill (the later one). Removing a Skill writes the record
//! with `removed_at`; restoring it writes the record without (§7 「删除能撤销」).

use std::collections::HashMap;

use dr_model::id::SkillId;
use dr_model::skill::{SkillError, SkillValue, validate_skill_value};
use dr_model::{DocId, Origin, Timestamp};
use loro::{
    CommitOptions, ExportMode, Frontiers, LoroDoc, LoroValue, ValueOrContainer, VersionVector,
};

use crate::core::{Committed, Core, Imported, check_borrowed, configured};
use crate::error::{DocError, Result};
use crate::peer::{PeerId, genesis_peer};
use crate::schema::{self, SKILL_GENESIS_VERSION, SKILL_SCHEMA_VERSION};

/// What a Skill's record keeps beside its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillInfo {
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// Set while the Skill is removed: lists, the Agent and the book switch
    /// treat it as gone; restoring clears it.
    pub removed_at: Option<Timestamp>,
}

/// Deterministic genesis of `skill:<id>`: `meta.v = 1` and `meta.doc`,
/// committed at timestamp 0.
pub fn genesis(id: &SkillId) -> Vec<u8> {
    let doc_id = DocId::Skill(id.clone()).to_string();
    let doc = configured();
    doc.set_peer_id(genesis_peer(&doc_id, SKILL_GENESIS_VERSION))
        .expect("genesis peer");
    let meta = doc.get_map(schema::skill::META);
    meta.insert(schema::meta::VERSION, SKILL_SCHEMA_VERSION)
        .expect("meta version");
    meta.insert(schema::meta::DOC, doc_id.as_str())
        .expect("meta doc");
    doc.commit_with(CommitOptions::new().timestamp(0));
    doc.export(ExportMode::all_updates())
        .expect("export skill genesis")
}

fn version_ok(v: &ValueOrContainer) -> bool {
    match v {
        ValueOrContainer::Value(LoroValue::I64(v)) => *v == SKILL_SCHEMA_VERSION,
        ValueOrContainer::Value(LoroValue::Double(v)) => *v == SKILL_SCHEMA_VERSION as f64,
        _ => false,
    }
}

fn check_identity(doc: &LoroDoc, id: &SkillId) -> Result<()> {
    check_borrowed(doc, &DocId::Skill(id.clone()), schema::meta::DOC)?;
    match doc.get_map(schema::skill::META).get(schema::meta::VERSION) {
        Some(v) if version_ok(&v) => Ok(()),
        _ => Err(DocError::NotInProfile("unsupported skill schema version")),
    }
}

/// Check an incoming update to `skill:<id>` before it is imported: the
/// header (when it has one) is this document's, and the merged Skill (when
/// there is one) passes the validator.
pub fn validate_import(
    id: &SkillId,
    current: &LoroDoc,
    bytes: &[u8],
) -> std::result::Result<(), String> {
    let incoming = configured();
    incoming.import(bytes).map_err(|e| e.to_string())?;
    let meta = incoming.get_map(schema::skill::META);
    if let Some(v) = meta.get(schema::meta::VERSION)
        && !version_ok(&v)
    {
        return Err("unsupported skill schema version".into());
    }
    let want_doc = DocId::Skill(id.clone()).to_string();
    if let Some(doc_val) = meta.get(schema::meta::DOC)
        && !matches!(doc_val, ValueOrContainer::Value(LoroValue::String(ref s)) if s.as_str() == want_doc)
    {
        return Err("skill identity mismatch".into());
    }
    let merged = configured();
    merged
        .import(
            &current
                .export(ExportMode::Snapshot)
                .map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
    if let Some(waiting) = current
        .export_pending_updates()
        .map_err(|e| e.to_string())?
    {
        merged.import(&waiting).map_err(|e| e.to_string())?;
    }
    merged.import(bytes).map_err(|e| e.to_string())?;
    let view = SkillDocView { doc: &merged };
    if view.record().is_some() {
        view.value().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Read-only view of a `skill:<id>` document.
#[derive(Clone, Copy)]
pub struct SkillDocView<'a> {
    doc: &'a LoroDoc,
}

impl SkillDocView<'_> {
    fn record(&self) -> Option<(loro::LoroMapValue, String)> {
        let Some(ValueOrContainer::Value(LoroValue::Map(record))) = self
            .doc
            .get_map(schema::skill::PAYLOAD)
            .get(schema::skill::RECORD)
        else {
            return None;
        };
        let info = match record.get(schema::skill::RECORD_INFO) {
            Some(LoroValue::Map(info)) => info.clone(),
            _ => return None,
        };
        let value = match record.get(schema::skill::VALUE) {
            Some(LoroValue::String(value)) => value.to_string(),
            _ => return None,
        };
        Some((info, value))
    }

    /// The record's `info` (`None` while only the genesis is there).
    pub fn info(&self) -> Option<SkillInfo> {
        let (m, _) = self.record()?;
        let ts = |key: &str| match m.get(key) {
            Some(LoroValue::I64(ms)) => Some(Timestamp(*ms)),
            _ => None,
        };
        Some(SkillInfo {
            created_at: ts("created_at").unwrap_or(Timestamp(0)),
            updated_at: ts("updated_at").unwrap_or(Timestamp(0)),
            removed_at: ts("removed_at"),
        })
    }

    /// The Skill, through the validator.
    pub fn value(&self) -> std::result::Result<SkillValue, SkillError> {
        let (_, raw) = self
            .record()
            .ok_or_else(|| SkillError::Malformed("the Skill has not been saved yet".into()))?;
        let value: SkillValue =
            serde_json::from_str(&raw).map_err(|e| SkillError::Malformed(e.to_string()))?;
        validate_skill_value(&value)?;
        Ok(value)
    }
}

/// Write transaction on a `skill:<id>` document. Does not commit.
pub struct SkillDocTxn<'a> {
    doc: &'a LoroDoc,
}

impl<'a> SkillDocTxn<'a> {
    pub fn view(&self) -> SkillDocView<'a> {
        SkillDocView { doc: self.doc }
    }

    /// Validate `value` and write it with `info` as the one record, whole.
    pub fn save(
        &mut self,
        info: &SkillInfo,
        value: &SkillValue,
    ) -> std::result::Result<(), SkillError> {
        validate_skill_value(value)?;
        let json =
            serde_json::to_string(value).map_err(|e| SkillError::Malformed(e.to_string()))?;
        let mut info_value: HashMap<String, LoroValue> = [
            ("created_at".to_owned(), LoroValue::from(info.created_at.0)),
            ("updated_at".to_owned(), LoroValue::from(info.updated_at.0)),
        ]
        .into_iter()
        .collect();
        if let Some(t) = info.removed_at {
            info_value.insert("removed_at".into(), LoroValue::from(t.0));
        }
        let record: HashMap<String, LoroValue> = [
            (
                schema::skill::RECORD_INFO.to_owned(),
                LoroValue::from(info_value),
            ),
            (schema::skill::VALUE.to_owned(), LoroValue::from(json)),
        ]
        .into_iter()
        .collect();
        self.doc
            .get_map(schema::skill::PAYLOAD)
            .insert(schema::skill::RECORD, LoroValue::from(record))
            .map_err(|e| SkillError::Malformed(e.to_string()))?;
        Ok(())
    }
}

/// A `skill:<id>` document held by the store.
pub struct BorrowedSkillDoc<'a> {
    doc: &'a LoroDoc,
}

impl<'a> BorrowedSkillDoc<'a> {
    pub fn new(doc: &'a LoroDoc, id: &SkillId) -> Result<Self> {
        check_identity(doc, id)?;
        Ok(Self { doc })
    }

    pub fn view(&self) -> SkillDocView<'_> {
        SkillDocView { doc: self.doc }
    }

    pub fn txn(&self) -> SkillDocTxn<'_> {
        SkillDocTxn { doc: self.doc }
    }
}

/// A standalone `skill:<id>` document (tests, tools).
pub struct SkillDoc {
    core: Core,
    id: SkillId,
}

impl SkillDoc {
    pub fn create(id: SkillId, peer: PeerId) -> Result<Self> {
        let doc_id = DocId::Skill(id.clone());
        let core = Core::load(doc_id, &genesis(&id), &[], Some(peer), schema::meta::DOC)?;
        check_identity(&core.doc, &id)?;
        Ok(Self { core, id })
    }

    pub fn view(&self) -> SkillDocView<'_> {
        SkillDocView {
            doc: &self.core.doc,
        }
    }

    pub fn edit<R>(
        &mut self,
        origin: Origin,
        f: impl FnOnce(&mut SkillDocTxn<'_>) -> Result<R>,
    ) -> (Result<R>, Option<Committed>) {
        let core = &self.core;
        core.transact(&origin, None, || {
            let mut txn = SkillDocTxn { doc: &core.doc };
            f(&mut txn)
        })
    }

    pub fn import(&mut self, bytes: &[u8], origin: Origin) -> Result<Imported> {
        validate_import(&self.id, &self.core.doc, bytes)
            .map_err(|_| DocError::NotInProfile("invalid skill update"))?;
        let pending = self.core.import(bytes, &origin)?;
        Ok(Imported {
            pending,
            repair: None,
        })
    }

    pub fn version(&self) -> VersionVector {
        self.core.version()
    }

    pub fn frontiers(&self) -> Frontiers {
        self.core.frontiers()
    }

    pub fn export_updates_since(&self, vv: &VersionVector) -> Result<Vec<u8>> {
        self.core.export_updates_since(vv)
    }

    pub fn export_snapshot(&self) -> Result<Vec<u8>> {
        self.core.export_snapshot()
    }
}
