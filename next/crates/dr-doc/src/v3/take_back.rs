//! Taking one write back out of a record others have written in since.
//!
//! An undo knows the record as it was before its step and as the step left
//! it. Where the record still says what the step left, it goes back to what
//! was there before; whatever was written since (by the Agent, by another
//! device) stays. A place both wrote in is left to the later one, and the
//! caller is told ([`TakenBack::kept`]).

use loro::{LoroMapValue, LoroValue};

use crate::v3::CollectionV3;
use crate::v3::read::EntrySnapshotV3;

/// What a record is to be after taking a step back.
pub struct TakenBack {
    /// `None`: the record is not there.
    pub value: Option<EntrySnapshotV3>,
    /// Something the step wrote was written again since, and was left.
    pub kept: bool,
}

/// See the module's documentation.
pub fn take_back(
    collection: CollectionV3,
    before: Option<&EntrySnapshotV3>,
    after: Option<&EntrySnapshotV3>,
    now: Option<&EntrySnapshotV3>,
) -> TakenBack {
    let mut kept = false;
    let value = merge(
        collection,
        &mut Vec::new(),
        before.map(|s| &s.value),
        after.map(|s| &s.value),
        now.map(|s| &s.value),
        &mut kept,
    )
    .map(|value| EntrySnapshotV3 { value });
    TakenBack { value, kept }
}

fn merge(
    collection: CollectionV3,
    path: &mut Vec<String>,
    before: Option<&LoroValue>,
    after: Option<&LoroValue>,
    now: Option<&LoroValue>,
    kept: &mut bool,
) -> Option<LoroValue> {
    if before == after || now == before {
        return now.cloned();
    }
    if now == after {
        return before.cloned();
    }
    let table = is_table(collection, path);
    let map = |value: Option<&LoroValue>| match value {
        Some(LoroValue::Map(map)) if table || !is_tagged(map) => Some(map.clone()),
        None if table => Some(LoroMapValue::default()),
        _ => None,
    };
    let (Some(old), Some(left), Some(current)) = (map(before), map(after), map(now)) else {
        // A stamp follows the write that set it.
        *kept |= !matches!(path.last().map(String::as_str), Some("updated_at"));
        return now.cloned();
    };
    let mut keys: Vec<&String> = old
        .keys()
        .chain(left.keys())
        .chain(current.keys())
        .collect();
    keys.sort();
    keys.dedup();
    let mut out: Vec<(String, LoroValue)> = Vec::new();
    for key in keys {
        path.push(key.clone());
        let value = merge(
            collection,
            path,
            old.get(key),
            left.get(key),
            current.get(key),
            kept,
        );
        path.pop();
        if let Some(value) = value {
            out.push((key.clone(), value));
        }
    }
    if out.is_empty() && before.is_none() {
        return None;
    }
    Some(LoroValue::Map(out.into_iter().collect()))
}

/// A field's value with its kind (`{"t": …, "v": …}`): one value.
fn is_tagged(map: &LoroMapValue) -> bool {
    map.contains_key("t") && map.contains_key("v")
}

/// The maps that only hold others' keys (an entry's fields, a scale's pins):
/// not there is the same as empty, and what is in them comes and goes one by
/// one. Every other map is a record: it is there or it is not.
fn is_table(collection: CollectionV3, path: &[String]) -> bool {
    let path: Vec<&str> = path.iter().map(String::as_str).collect();
    match (collection, path.as_slice()) {
        (CollectionV3::Entries, ["fields" | "overrides"] | ["fields", _]) => true,
        (CollectionV3::Entries, [key]) => ["kv:", "media:", "module:"]
            .iter()
            .any(|prefix| key.starts_with(prefix)),
        (CollectionV3::TimelineViews, ["placements" | "pins" | "layer_names" | "hidden_lanes"]) => {
            true
        }
        (CollectionV3::PlotGrids, ["rows" | "cols" | "cells"]) => true,
        (CollectionV3::Templates, ["modules" | "settings" | "verbs"]) => true,
        _ => false,
    }
}
