//! What the islands remember per book and Tab on this device
//! (`Workspace::book_memory`): the camera, the paragraph lines, the hidden
//! relation kinds and the islands the author moved.
//!
//! 2026-12-06 作者定：左栏铺满的「关系」删掉. The relation canvas's layout
//! choice, its settled positions and their signature are no longer written,
//! and what an earlier build wrote under them is not read.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Key under `Workspace::book_memory` storing per-book Element Overview view state.
pub const MEMORY_KEY: &str = "element-overview";

/// Per-book view memory persisted via `Workspace::set_book_memory`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverviewMemory {
    pub pan: Option<[f32; 2]>,
    pub zoom: Option<f32>,
    pub lines_on: Option<bool>,
    /// 「聚焦」: only the lines between cards in sight.
    pub focus: Option<bool>,
    pub line_threshold: Option<u32>,
    pub hidden_relation_types: Vec<String>,
    pub pinned_islands: BTreeMap<String, [i32; 2]>,
    /// Where the other islands stand beside those: left edge, rows from the
    /// middle, above (-1) or below (1) it.
    pub stood_islands: BTreeMap<String, [i32; 3]>,
}

#[derive(Serialize, Deserialize)]
struct StoredOverviewMemory {
    #[serde(default)]
    v: u32,
    #[serde(default)]
    pan: Option<[f32; 2]>,
    #[serde(default)]
    zoom: Option<f32>,
    #[serde(default)]
    lines_on: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    focus: Option<bool>,
    #[serde(default)]
    line_threshold: Option<u32>,
    #[serde(default)]
    hidden_relation_types: Vec<String>,
    #[serde(default)]
    pinned_islands: BTreeMap<String, [i32; 2]>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    stood_islands: BTreeMap<String, [i32; 3]>,
}

pub fn parse_overview_memory(raw: Option<&Value>) -> OverviewMemory {
    let Some(raw) = raw else {
        return OverviewMemory::default();
    };
    let parsed: StoredOverviewMemory = match raw {
        Value::String(s) => match serde_json::from_str(s) {
            Ok(p) => p,
            Err(_) => return OverviewMemory::default(),
        },
        other => match serde_json::from_value(other.clone()) {
            Ok(p) => p,
            Err(_) => return OverviewMemory::default(),
        },
    };
    OverviewMemory {
        pan: parsed.pan.filter(|p| p[0].is_finite() && p[1].is_finite()),
        zoom: parsed.zoom.filter(|z| z.is_finite() && *z > 0.0),
        lines_on: parsed.lines_on,
        focus: parsed.focus,
        line_threshold: parsed.line_threshold.filter(|t| *t >= 1),
        hidden_relation_types: parsed.hidden_relation_types,
        pinned_islands: parsed.pinned_islands,
        stood_islands: parsed.stood_islands,
    }
}

pub fn serialize_overview_memory(record: &OverviewMemory) -> Value {
    let stored = StoredOverviewMemory {
        v: 3,
        pan: record.pan,
        zoom: record.zoom,
        lines_on: record.lines_on,
        focus: record.focus,
        line_threshold: record.line_threshold,
        hidden_relation_types: record.hidden_relation_types.clone(),
        pinned_islands: record.pinned_islands.clone(),
        stood_islands: record.stood_islands.clone(),
    };
    serde_json::to_value(stored).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_roundtrips_and_writes_no_relation_layout() {
        assert_eq!(parse_overview_memory(None), OverviewMemory::default());
        let record = OverviewMemory {
            pan: Some([12.5, -3.0]),
            zoom: Some(0.8),
            lines_on: Some(false),
            focus: Some(true),
            line_threshold: Some(3),
            hidden_relation_types: vec!["rt".into()],
            pinned_islands: BTreeMap::from([("isl".into(), [2, -1])]),
            stood_islands: BTreeMap::from([("other".into(), [-4, 0, 1])]),
        };
        let value = serialize_overview_memory(&record);
        assert_eq!(parse_overview_memory(Some(&value)), record);
        let stored = value.as_object().unwrap();
        for gone in ["mode", "positions", "signature"] {
            assert!(!stored.contains_key(gone), "{gone} is not written");
        }
    }
}
