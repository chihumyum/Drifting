//! Checking updates from elsewhere before a document takes them.
//!
//! The checks take every update that is about to be imported at once: a
//! device catching up may hold a thousand small ones, and each check of the
//! merged document costs a copy of it. When they refuse, the caller finds
//! the one to leave out by asking again with fewer.

use loro::{ExportMode, LoroDoc, LoroError, LoroValue, ValueOrContainer};

use crate::core::configured;
use crate::schema;

/// Why updates from elsewhere are not imported.
#[derive(Debug, PartialEq)]
pub enum UpdateRefusal {
    /// Loro cannot read the bytes.
    Unreadable(LoroError),
    /// They belong to another document.
    OtherDocument(String),
    /// They build on changes the document does not have, and this kind of
    /// document only takes changes it can judge at once: import them again
    /// when the others have arrived.
    MissingDependencies,
    /// Readable, but not something this version keeps in such a document
    /// (another schema version, a value it does not know).
    Content(String),
}

impl std::fmt::Display for UpdateRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(e) => write!(f, "unreadable update: {e}"),
            Self::OtherDocument(found) => write!(f, "the update belongs to {found}"),
            Self::MissingDependencies => {
                f.write_str("the update depends on changes this device does not have yet")
            }
            Self::Content(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for UpdateRefusal {}

impl From<LoroError> for UpdateRefusal {
    fn from(e: LoroError) -> Self {
        Self::Unreadable(e)
    }
}

impl From<loro::LoroEncodeError> for UpdateRefusal {
    fn from(e: loro::LoroEncodeError) -> Self {
        Self::Content(format!("the document cannot be copied: {e}"))
    }
}

/// A copy of `doc` with `updates` merged in. What `doc` itself still holds
/// back for a missing dependency goes along: a snapshot leaves it out, and
/// one of `updates` may bring what it waits for.
pub fn merged_copy(doc: &LoroDoc, updates: &[&[u8]]) -> Result<LoroDoc, UpdateRefusal> {
    let merged = configured();
    merged.import(&doc.export(ExportMode::Snapshot)?)?;
    if let Some(waiting) = doc.export_pending_updates()? {
        merged.import(&waiting)?;
    }
    for update in updates {
        merged.import(update)?;
    }
    Ok(merged)
}

/// Check the `meta` header of every update that carries one: the schema
/// version is one `version_ok` takes and the document is `doc_id`. (All
/// records of the library keep the header in the same place.)
pub(crate) fn check_headers(
    updates: &[&[u8]],
    doc_id: &str,
    version_ok: fn(&ValueOrContainer) -> bool,
) -> Result<(), UpdateRefusal> {
    for update in updates {
        let alone = configured();
        alone.import(update)?;
        let meta = alone.get_map(schema::meta::ROOT);
        if let Some(v) = meta.get(schema::meta::VERSION)
            && !version_ok(&v)
        {
            return Err(UpdateRefusal::Content("unsupported schema version".into()));
        }
        match meta.get(schema::meta::DOC) {
            None => {}
            Some(ValueOrContainer::Value(LoroValue::String(s))) if s.as_str() == doc_id => {}
            Some(other) => {
                return Err(UpdateRefusal::OtherDocument(match other {
                    ValueOrContainer::Value(LoroValue::String(s)) => s.to_string(),
                    _ => "an unreadable document id".into(),
                }));
            }
        }
    }
    Ok(())
}
