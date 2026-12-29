//! Typed writers for a universal kernel v3 book document (`kernel-v3.md`).

use std::cell::RefCell;
use std::collections::HashMap;

use dr_model::id::*;
use dr_model::kind::*;
use dr_model::pos::PosKey;
use dr_model::shared::{
    Asset, BlockSnapshot, EntityRef, KvEntry, PLOT_DEFAULT_LINES, normalize_relation_type_name,
};
use dr_model::v3::*;
use dr_model::{DocId, Timestamp};
use loro::{
    CommitOptions, ContainerID, ContainerType, ExportMode, LoroDoc, LoroMap, LoroTree, LoroValue,
    TreeID, TreeParentId,
};

use crate::anchor::Anchor;
use crate::catalog::EntitySnapshot;
use crate::catalog::fields::{comment_part_to_loro, set};
use crate::catalog::read::forest;
use crate::catalog::write::{MemoryWriter, PlotGridWriter};
use crate::error::{DocError, Result};
use crate::nested::{Nested as _, empty};
use crate::peer::seed_peer;
use crate::schema::book_v3;
use crate::v3::CollectionV3;
use crate::v3::read::{BookViewV3, EntrySnapshotV3, RepairPlanV3, TimelineFieldV3};

const TODO_SEED_V3: &str = "comment-v5-2";
/// A marker's seed also says that it follows its line.
const MARKER_SEED_V3: &str = "comment-v5-3";
const PLOT_GRID_SEED_V3: &str = "plot-grid-v3-1";

const TODO_SEED_KEYS_V3: &[&str] = &[
    "origin",
    "target_kind",
    "target",
    "module",
    "target_block",
    "projection",
    "projection_block",
    "body",
    "status",
    "follows_line",
];

/// Open transaction on a v3 book document; see [`crate::v3::BookDocV3::edit`].
pub struct BookTxnV3<'a> {
    pub(crate) view: BookViewV3<'a>,
}

fn put_kv(map: &LoroMap, list: &str, e: &KvEntry) -> Result<()> {
    let entries = map.nested(list)?;
    let m = entries.nested(e.id.as_str())?;
    m.insert("key", e.key.as_str())?;
    m.insert("value", e.value.as_str())?;
    set(&m, "pos", e.pos.as_ref())?;
    Ok(())
}

fn remove_kv(map: &LoroMap, list: &str, id: &KvEntryId) -> Result<()> {
    let entries = map.nested(list)?;
    if entries.get(id.as_str()).is_some() {
        entries.delete(id.as_str())?;
    }
    Ok(())
}

fn put_anchor(map: &LoroMap, key: &str, a: Option<&Anchor>) -> Result<()> {
    match a {
        Some(a) => {
            let e = a.encode();
            let m = map.nested(key)?;
            m.insert("start", LoroValue::from(e.start))?;
            m.insert("end", LoroValue::from(e.end))?;
        }
        None => {
            if map.get(key).is_some() {
                map.delete(key)?;
            }
        }
    }
    Ok(())
}

fn set_text(map: &LoroMap, key: &str, s: &str) -> Result<()> {
    let t = map.ensure_mergeable_text(key)?;
    t.update(s, Default::default())
        .map_err(|_| DocError::Loro(loro::LoroError::ArgErr("text update timed out".into())))?;
    Ok(())
}

fn set_ref(map: &LoroMap, kind_key: &str, id_key: &str, r: Option<&EntityRef>) -> Result<()> {
    set(map, kind_key, r.map(|r| &r.kind))?;
    set(map, id_key, r.map(|r| r.id.as_str()))?;
    Ok(())
}

pub(crate) fn encode_field_value(val: &FieldValue) -> LoroValue {
    match val {
        FieldValue::Bool(b) => LoroValue::Bool(*b),
        FieldValue::Number(n) => LoroValue::Double(if n.is_finite() { *n } else { 0.0 }),
        FieldValue::Text(s) => LoroValue::from(s.as_str()),
        FieldValue::List(items) => LoroValue::List(
            items
                .iter()
                .map(|s| LoroValue::from(s.as_str()))
                .collect::<Vec<_>>()
                .into(),
        ),
        FieldValue::Null => LoroValue::Null,
    }
}

pub(crate) fn write_level_settings_override(
    map: &LoroMap,
    ov: &LevelSettingsOverride,
) -> Result<()> {
    match &ov.default_template {
        Some(Some(t)) => {
            map.insert("default_template", t.as_str())?;
        }
        Some(None) => {
            map.insert("default_template", LoroValue::Null)?;
        }
        None => {
            if map.get("default_template").is_some() {
                map.delete("default_template")?;
            }
        }
    }
    set(map, "display", ov.display.as_ref())?;
    set(map, "auto_link", ov.auto_link)?;
    set(map, "accept", ov.accept)?;
    match &ov.home {
        Some(Some(h)) => {
            map.insert("home", h.as_str())?;
        }
        Some(None) => {
            map.insert("home", LoroValue::Null)?;
        }
        None => {
            if map.get("home").is_some() {
                map.delete("home")?;
            }
        }
    }
    set(map, "format_shortcuts", ov.format_shortcuts.as_ref())?;
    if map.get("lane").is_some() {
        map.delete("lane")?;
    }
    Ok(())
}

pub(crate) fn encode_tab_mount(mount: &TabMount) -> LoroValue {
    let mut m = std::collections::HashMap::<String, LoroValue>::new();
    match mount {
        TabMount::Root => {
            m.insert("kind".into(), "root".into());
        }
        TabMount::Entry { entry } => {
            m.insert("kind".into(), "entry".into());
            m.insert("entry".into(), entry.as_str().into());
        }
        TabMount::View { view } => {
            m.insert("kind".into(), "view".into());
            m.insert("view".into(), view.as_str().into());
        }
        TabMount::Book => {
            m.insert("kind".into(), "book".into());
        }
    }
    LoroValue::from(m)
}

/// Writes `meta` of a book document (`v = 5`).
pub struct MetaWriterV3 {
    map: LoroMap,
}

impl MetaWriterV3 {
    pub fn name(&self, v: &str) -> Result<&Self> {
        set(&self.map, "name", v)?;
        Ok(self)
    }

    pub fn summary(&self, v: &str) -> Result<&Self> {
        set(&self.map, "summary", v)?;
        Ok(self)
    }

    pub fn deleted_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "deleted_at", v)?;
        Ok(self)
    }

    pub fn created_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "created_at", v)?;
        Ok(self)
    }
}

/// Writes `project` of a book document (`kernel-v5.md` §2 & §10).
pub struct ProjectWriterV3 {
    map: LoroMap,
}

impl ProjectWriterV3 {
    pub fn source(&self, pt: Option<&ProjectTemplateRef>) -> Result<&Self> {
        match pt {
            Some(pt) => {
                let m = self.map.nested("source")?;
                set(&m, "id", pt.id.as_str())?;
                set(&m, "version", pt.version)?;
                set(&m, "origin", pt.origin.as_ref().map(|o| o.as_str()))?;
                set(&m, "name", pt.name.as_deref().filter(|s| !s.is_empty()))?;
                match pt.credit.as_ref().filter(|c| !c.is_empty()) {
                    Some(c) => {
                        let cm = m.nested("credit")?;
                        set(
                            &cm,
                            "author",
                            (!c.author.is_empty()).then_some(c.author.as_str()),
                        )?;
                    }
                    None => {
                        if m.get("credit").is_some() {
                            m.delete("credit")?;
                        }
                    }
                }
            }
            None => {
                if self.map.get("source").is_some() {
                    self.map.delete("source")?;
                }
            }
        }
        Ok(self)
    }

    pub fn agent(&self, cfg: Option<&TemplateAgentConfig>) -> Result<&Self> {
        match cfg {
            Some(cfg)
                if !(cfg.name.is_empty()
                    && cfg.description.is_empty()
                    && cfg.instructions.is_empty()) =>
            {
                let m = self.map.nested("agent")?;
                set(&m, "name", cfg.name.as_str())?;
                set(&m, "description", cfg.description.as_str())?;
                set(&m, "instructions", cfg.instructions.as_str())?;
            }
            _ => {
                if self.map.get("agent").is_some() {
                    self.map.delete("agent")?;
                }
            }
        }
        Ok(self)
    }

    /// The book turned on with these targets (`None`: no book record).
    pub fn book(&self, book: Option<&ProjectBook>) -> Result<&Self> {
        match book {
            Some(b) => {
                let m = self.map.nested("book")?;
                set(&m, "on", true)?;
                set(&m, "word_target", b.word_target_set)?;
                set(&m, "daily_word_target", b.daily_word_target_set)?;
            }
            None => {
                if self.map.get("book").is_some() {
                    self.map.delete("book")?;
                }
            }
        }
        Ok(self)
    }

    /// Turns the book on or off; its targets stay where they are.
    pub fn book_on(&self, on: bool) -> Result<&Self> {
        let m = self.map.nested("book")?;
        set(&m, "on", on)?;
        Ok(self)
    }

    pub fn book_word_target(&self, wt: Option<i64>) -> Result<&Self> {
        let m = self.map.nested("book")?;
        set(&m, "word_target", wt)?;
        Ok(self)
    }

    pub fn book_daily_word_target(&self, dwt: Option<i64>) -> Result<&Self> {
        let m = self.map.nested("book")?;
        set(&m, "daily_word_target", dwt)?;
        Ok(self)
    }

    /// Write one tab record (`pos`, `mount`). A tab has no name; an old
    /// `name` key already stored is left as it is and never read.
    pub fn put_tab(&self, tab: &ProjectTab) -> Result<&Self> {
        let tabs = self.map.nested("tabs")?;
        let t = tabs.nested(tab.id.as_str())?;
        set(&t, "pos", tab.pos.as_ref())?;
        t.insert("mount", encode_tab_mount(&tab.mount))?;
        Ok(self)
    }

    /// Write what a stored tab is called once the entry it mounts is deleted
    /// for good (`gone_title`, `TAB-KEEPS-GONE-NAME`). A tab not stored is
    /// left alone: only 「全部」 can be unstored, and it mounts no entry.
    pub fn tab_gone_title(&self, id: &TabId, title: &str) -> Result<&Self> {
        let tabs = self.map.nested("tabs")?;
        if tabs.get(id.as_str()).is_some() {
            let t = tabs.nested(id.as_str())?;
            set(&t, "gone_title", title)?;
        }
        Ok(self)
    }

    pub fn move_tab(&self, id: &TabId, pos: Option<&PosKey>) -> Result<&Self> {
        let tabs = self.map.nested("tabs")?;
        let t = tabs.nested(id.as_str())?;
        set(&t, "pos", pos)?;
        Ok(self)
    }

    pub fn remove_tab(&self, id: &TabId) -> Result<&Self> {
        let tabs = self.map.nested("tabs")?;
        if tabs.get(id.as_str()).is_some() {
            tabs.delete(id.as_str())?;
        }
        Ok(self)
    }

    /// Turn imported Skill `id` on or off in this book (`project.skills_off`,
    /// `skills.md` §3): off is `id → true`, on takes the key away, so two
    /// devices switching different Skills at once keep both.
    pub fn skill_on(&self, id: &SkillId, on: bool) -> Result<&Self> {
        let off = self.map.nested(book_v3::SKILLS_OFF)?;
        if on {
            if off.get(id.as_str()).is_some() {
                off.delete(id.as_str())?;
            }
        } else {
            off.insert(id.as_str(), true)?;
        }
        Ok(self)
    }

    pub fn set_full(&self, def: &ProjectDefinition) -> Result<&Self> {
        self.source(def.source.as_ref())?
            .agent(def.agent.as_ref())?
            .book(def.book.as_ref())?;
        let tabs = self.map.nested("tabs")?;
        let want: std::collections::HashSet<&str> =
            def.tabs.iter().map(|t| t.id.as_str()).collect();
        let have: Vec<String> = tabs.keys().map(|k| k.to_string()).collect();
        for k in have {
            if !want.contains(k.as_str()) {
                tabs.delete(&k)?;
            }
        }
        for tab in &def.tabs {
            self.put_tab(tab)?;
        }
        Ok(self)
    }
}

/// Writes one entry template in `templates`.
pub struct TemplateWriterV3 {
    map: LoroMap,
}

impl TemplateWriterV3 {
    /// The switch a new entry of this template starts with.
    pub fn level(&self, v: bool) -> Result<&Self> {
        set(&self.map, "level", v)?;
        Ok(self)
    }

    /// Whether entries of this template take part in auto-linking.
    pub fn linkable(&self, v: bool) -> Result<&Self> {
        set(&self.map, "linkable", v)?;
        Ok(self)
    }

    pub fn name(&self, v: &str) -> Result<&Self> {
        set(&self.map, "name", v)?;
        Ok(self)
    }

    pub fn mark(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "mark", v)?;
        Ok(self)
    }

    pub fn color(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "color", v)?;
        Ok(self)
    }

    pub fn agent(&self, cfg: Option<&TemplateAgentConfig>) -> Result<&Self> {
        match cfg {
            Some(cfg) => {
                let m = self.map.nested("agent")?;
                set(&m, "name", cfg.name.as_str())?;
                set(&m, "description", cfg.description.as_str())?;
                set(&m, "instructions", cfg.instructions.as_str())?;
            }
            None => {
                if self.map.get("agent").is_some() {
                    self.map.delete("agent")?;
                }
            }
        }
        Ok(self)
    }

    pub fn put_module(&self, spec: &ModuleSpec) -> Result<&Self> {
        let modules = self.map.nested("modules")?;
        let m = modules.nested(spec.id.as_str())?;
        set(&m, "kind", &spec.kind)?;
        set(&m, "name", spec.name.as_str())?;
        set(&m, "pos", spec.pos.as_ref())?;
        match &spec.agent {
            Some(a) => {
                let am = m.nested("agent")?;
                set(&am, "writable", a.writable)?;
                set(&am, "read_tier", a.read_tier.as_deref())?;
                set(&am, "instructions", a.instructions.as_str())?;
            }
            None => {
                if m.get("agent").is_some() {
                    m.delete("agent")?;
                }
            }
        }
        let cfg = m.nested("config")?;
        set(&cfg, "show_outline", spec.config.show_outline)?;
        set(&cfg, "task_todos", spec.config.task_todos)?;
        set(&cfg, "in_book", spec.config.in_book)?;
        set(&cfg, "aliases_field", spec.config.aliases_field.as_deref())?;
        set(&cfg, "color_field", spec.config.color_field.as_deref())?;
        set(&cfg, "status_field", spec.config.status_field.as_deref())?;
        set(&cfg, "summary_field", spec.config.summary_field.as_deref())?;
        set(
            &cfg,
            "portrait_field",
            spec.config.portrait_field.as_deref(),
        )?;
        set(&cfg, "default_rows", spec.config.default_rows as i64)?;
        set(&cfg, "default_cols", spec.config.default_cols as i64)?;
        set(&cfg, "arrangement", spec.config.arrangement.as_ref())?;
        set(&cfg, "module", spec.config.module.as_ref())?;
        let defs_list: Vec<LoroValue> = spec
            .config
            .defs
            .iter()
            .map(|f| {
                let opts = LoroValue::List(
                    f.options
                        .iter()
                        .map(|o| LoroValue::from(o.as_str()))
                        .collect::<Vec<_>>()
                        .into(),
                );
                let mut pairs: Vec<(String, LoroValue)> = vec![
                    ("id".into(), f.id.as_str().into()),
                    ("name".into(), f.name.as_str().into()),
                    ("field_type".into(), f.field_type.as_str().into()),
                    ("options".into(), opts),
                ];
                if let Some(tt) = &f.target_template {
                    pairs.push(("target_template".into(), tt.as_str().into()));
                }
                if let Some(dv) = f
                    .default_value
                    .as_ref()
                    .filter(|v| !matches!(v, FieldValue::Null))
                {
                    pairs.push(("default_value".into(), encode_field_value(dv)));
                }
                if let Some(pos) = &f.pos {
                    pairs.push(("pos".into(), pos.as_str().into()));
                }
                LoroValue::Map(pairs.into())
            })
            .collect();
        cfg.insert("defs", LoroValue::List(defs_list.into()))?;
        let init_kv = cfg.nested("initial_kv")?;
        for k in init_kv.keys() {
            if !spec
                .config
                .initial_kv
                .iter()
                .any(|kv| kv.id.as_str() == &*k)
            {
                init_kv.delete(&k)?;
            }
        }
        for kv in &spec.config.initial_kv {
            put_kv(&cfg, "initial_kv", kv)?;
        }
        Ok(self)
    }

    pub fn remove_module(&self, id: &ModuleId) -> Result<&Self> {
        let modules = self.map.nested("modules")?;
        if modules.get(id.as_str()).is_some() {
            modules.delete(id.as_str())?;
        }
        Ok(self)
    }

    pub fn settings(&self, ov: &LevelSettingsOverride) -> Result<&Self> {
        let s = self.map.nested("settings")?;
        write_level_settings_override(&s, ov)?;
        Ok(self)
    }

    pub fn put_verb(&self, verb: &TemplateVerb) -> Result<&Self> {
        let verbs = self.map.nested("verbs")?;
        let v = verbs.nested(&verb.id)?;
        set(&v, "name", verb.name.as_str())?;
        set(&v, "description", verb.description.as_str())?;
        set(&v, "target_template", verb.target_template.as_ref())?;
        set(&v, "pos", verb.pos.as_ref())?;
        Ok(self)
    }

    pub fn remove_verb(&self, verb_id: &str) -> Result<&Self> {
        let verbs = self.map.nested("verbs")?;
        if verbs.get(verb_id).is_some() {
            verbs.delete(verb_id)?;
        }
        Ok(self)
    }

    pub fn deleted_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "deleted_at", v)?;
        Ok(self)
    }

    /// Write all fields of `tpl` into this template map.
    pub fn set_full(&self, tpl: &EntryTemplate) -> Result<&Self> {
        self.name(&tpl.name)?
            .mark(tpl.mark.as_deref())?
            .color(tpl.color.as_deref())?
            .agent(tpl.agent.as_ref())?
            .level(tpl.level)?
            .linkable(tpl.linkable)?
            .settings(&tpl.settings)?
            .deleted_at(tpl.deleted_at)?;
        let modules = self.map.nested("modules")?;
        let want_mods: std::collections::HashSet<&str> =
            tpl.modules.iter().map(|m| m.id.as_str()).collect();
        let stale_mods: Vec<String> = modules
            .keys()
            .filter(|k| !want_mods.contains(k.as_ref()))
            .map(|k| k.to_string())
            .collect();
        for k in stale_mods {
            modules.delete(&k)?;
        }
        for m in &tpl.modules {
            self.put_module(m)?;
        }
        let verbs = self.map.nested("verbs")?;
        let want_verbs: std::collections::HashSet<&str> =
            tpl.verbs.iter().map(|v| v.id.as_str()).collect();
        let stale_verbs: Vec<String> = verbs
            .keys()
            .filter(|k| !want_verbs.contains(k.as_ref()))
            .map(|k| k.to_string())
            .collect();
        for k in stale_verbs {
            verbs.delete(&k)?;
        }
        for v in &tpl.verbs {
            self.put_verb(v)?;
        }
        Ok(self)
    }
}

/// Writes metadata on one node of the `entries` `LoroTree`.
pub struct EntryWriterV3 {
    pub(crate) map: LoroMap,
}

impl EntryWriterV3 {
    pub fn title(&self, v: &str) -> Result<&Self> {
        set(&self.map, "title", v)?;
        Ok(self)
    }

    pub fn mark(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "mark", v)?;
        Ok(self)
    }

    pub fn template(&self, v: Option<&EntryTemplateId>) -> Result<&Self> {
        set(&self.map, "template", v)?;
        Ok(self)
    }

    /// The entry's own switch (`层级`). Turning it off while entries live
    /// under it goes through [`EntriesTreeWriterV3::switch_level_off`].
    pub fn level(&self, v: bool) -> Result<&Self> {
        set(&self.map, "level", v)?;
        Ok(self)
    }

    /// The entry's own 「自动链接」 (`auto_link`, `kernel-v5.md` §16). Off is
    /// stored as absent, as every entry written before the switch existed.
    pub fn auto_link(&self, v: bool) -> Result<&Self> {
        set(&self.map, "auto_link", v.then_some(true))?;
        Ok(self)
    }

    /// Only the level's own 「自动链接」 in `overrides` (`None`: inherit),
    /// leaving its other overrides as they are.
    pub fn below_auto_link(&self, v: Option<bool>) -> Result<&Self> {
        let m = self.map.nested("overrides")?;
        set(&m, "auto_link", v)?;
        Ok(self)
    }

    /// Only the entry's own 「收别处的条目」 in `overrides` (`None`: its
    /// template's), leaving its other overrides as they are. Hanging an
    /// entry on a lane from the bottom panel turns it on (2026-12-04).
    pub fn accept(&self, v: Option<bool>) -> Result<&Self> {
        let m = self.map.nested("overrides")?;
        set(&m, "accept", v)?;
        Ok(self)
    }

    pub fn overrides(&self, ov: Option<&LevelSettingsOverride>) -> Result<&Self> {
        match ov {
            Some(ov) if !ov.is_empty() => {
                let m = self.map.nested("overrides")?;
                write_level_settings_override(&m, ov)?;
            }
            _ => {
                if self.map.get("overrides").is_some() {
                    self.map.delete("overrides")?;
                }
            }
        }
        Ok(self)
    }

    pub fn set_field(
        &self,
        module: &ModuleId,
        field_id: &str,
        value: Option<&FieldValue>,
    ) -> Result<&Self> {
        let fields = self.map.nested("fields")?;
        let mod_map = fields.nested(module.as_str())?;
        match value {
            Some(v) => {
                mod_map.insert(field_id, encode_field_value(v))?;
            }
            None => {
                if mod_map.get(field_id).is_some() {
                    mod_map.delete(field_id)?;
                }
            }
        }
        Ok(self)
    }

    pub fn put_kv(&self, module: &ModuleId, entry: &KvEntry) -> Result<&Self> {
        put_kv(&self.map, &format!("kv:{module}"), entry)?;
        Ok(self)
    }

    pub fn remove_kv(&self, module: &ModuleId, id: &KvEntryId) -> Result<&Self> {
        remove_kv(&self.map, &format!("kv:{module}"), id)?;
        Ok(self)
    }

    pub fn put_media(&self, module: &ModuleId, item: &MediaItem) -> Result<&Self> {
        let items = self.map.nested(&format!("media:{module}"))?;
        let m = items.nested(item.id.as_str())?;
        m.insert("asset", item.asset.as_str())?;
        m.insert("caption", item.caption.as_str())?;
        set(&m, "pos", item.pos.as_ref())?;
        Ok(self)
    }

    pub fn remove_media(&self, module: &ModuleId, id: &MediaItemId) -> Result<&Self> {
        let items = self.map.nested(&format!("media:{module}"))?;
        if items.get(id.as_str()).is_some() {
            items.delete(id.as_str())?;
        }
        Ok(self)
    }

    /// This entry's own arrangement of its media module `module`
    /// (`arrangement:<module>`); `None` goes back to the template's.
    pub fn arrangement(
        &self,
        module: &ModuleId,
        arrangement: Option<&MediaArrangement>,
    ) -> Result<&Self> {
        set(&self.map, &format!("arrangement:{module}"), arrangement)?;
        Ok(self)
    }

    pub fn primary(&self, host: Option<&EntryId>) -> Result<&Self> {
        set(&self.map, "primary", host)?;
        Ok(self)
    }

    /// Restore only the stored primary field, including absence/null, without
    /// restoring the entry's title, template, tree position or other metadata.
    pub fn restore_primary(&self, value: Option<&LoroValue>) -> Result<&Self> {
        match value {
            Some(value) => self.map.insert("primary", value.clone())?,
            None if self.map.get("primary").is_some() => self.map.delete("primary")?,
            None => {}
        }
        Ok(self)
    }

    pub fn created_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "created_at", v)?;
        Ok(self)
    }

    pub fn updated_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "updated_at", v)?;
        Ok(self)
    }

    pub fn deleted_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "deleted_at", v)?;
        Ok(self)
    }

    /// The entry's metadata as `old` has it; where the entry lives stays.
    pub fn restore(&self, old: &EntrySnapshotV3) -> Result<()> {
        let map = &self.map;

        for scalar_key in [
            "title",
            "mark",
            "template",
            "level",
            "auto_link",
            "primary",
            "created_at",
            "updated_at",
            "deleted_at",
        ] {
            match old.field(scalar_key) {
                Some(v) => map.insert(scalar_key, v.clone())?,
                None => set(map, scalar_key, None::<&str>)?,
            }
        }

        // Restore `overrides`
        match old.field("overrides") {
            Some(LoroValue::Map(want)) => {
                let sub = map.nested("overrides")?;
                sync_nested_map(&sub, want)?;
            }
            _ => empty_nested(map, "overrides")?,
        }

        // Restore `fields` (`module_id -> { field_id -> value }`)
        match old.field("fields") {
            Some(LoroValue::Map(want_mods)) => {
                let fields_map = map.nested("fields")?;
                let have_mods: Vec<String> = fields_map.keys().map(|k| k.to_string()).collect();
                for m in have_mods {
                    if !want_mods.contains_key(&m) {
                        empty_nested(&fields_map, &m)?;
                    }
                }
                for (m, mv) in want_mods.iter() {
                    if let LoroValue::Map(want_fields) = mv {
                        let sub = fields_map.nested(m)?;
                        sync_nested_map(&sub, want_fields)?;
                    }
                }
            }
            _ => {
                if let Some(fields) = nested_of(map, "fields") {
                    for module in fields.keys().map(|k| k.to_string()).collect::<Vec<_>>() {
                        empty_nested(&fields, &module)?;
                    }
                }
            }
        }

        // Restore all `kv:<module_id>` and `media:<module_id>` maps
        let is_module_table = |k: &str| k.starts_with("kv:") || k.starts_with("media:");
        let have_table_keys: Vec<String> = map
            .keys()
            .filter(|k| is_module_table(k))
            .map(|k| k.to_string())
            .collect();
        let want_table_keys: Vec<String> = old
            .keys()
            .into_iter()
            .filter(|k| is_module_table(k))
            .collect();
        for k in &have_table_keys {
            if !want_table_keys.contains(k) {
                empty_nested(map, k)?;
            }
        }
        for k in &want_table_keys {
            if let Some(LoroValue::Map(want_rows)) = old.field(k) {
                let sub = map.nested(k)?;
                sync_nested_map(&sub, want_rows)?;
            }
        }

        // Restore the entry's values for custom modules (`module:<module>`,
        // `custom-modules.md` §7): lists keep their items' containers.
        crate::v3::modules::restore_entry_values(
            map,
            &|k: &str| old.field(k).cloned(),
            &old.keys(),
        )?;

        // Restore the entry's own media arrangements (`arrangement:<module>`).
        let is_arrangement = |k: &str| k.starts_with("arrangement:");
        let have: Vec<String> = map
            .keys()
            .filter(|k| is_arrangement(k))
            .map(|k| k.to_string())
            .collect();
        let want: Vec<String> = old
            .keys()
            .into_iter()
            .filter(|k| is_arrangement(k))
            .collect();
        for k in have.iter().filter(|k| !want.contains(k)) {
            map.delete(k)?;
        }
        for k in &want {
            if let Some(v) = old.field(k) {
                map.insert(k, v.clone())?;
            }
        }
        Ok(())
    }
}

/// Writes the `entries` `LoroTree`.
pub struct EntriesTreeWriterV3<'a> {
    view: BookViewV3<'a>,
    tree: LoroTree,
    /// The tree node of every entry, kept between calls ([`Self::indexed`]).
    index: Option<RefCell<HashMap<String, TreeID>>>,
}

impl EntriesTreeWriterV3<'_> {
    /// Keep the index of the tree's nodes instead of reading the whole tree
    /// for each entry, for a caller that writes all of them. Only while this
    /// writer alone makes and deletes entries: others' would be missed.
    pub fn indexed(self) -> Self {
        let index = self.read_index();
        Self {
            index: Some(RefCell::new(index)),
            ..self
        }
    }

    fn read_index(&self) -> HashMap<String, TreeID> {
        self.view
            .tree_index(book_v3::ENTRIES)
            .into_iter()
            .filter_map(|(id, copies)| Some((id, *copies.first()?)))
            .collect()
    }

    fn find(&self, id: &EntryId) -> Option<TreeID> {
        match &self.index {
            Some(index) => index.borrow().get(id.as_str()).copied(),
            None => self
                .view
                .tree_index(book_v3::ENTRIES)
                .get(id.as_str())
                .and_then(|v| v.first().copied()),
        }
    }

    fn made(&self, id: &EntryId, node: TreeID) {
        if let Some(index) = &self.index {
            index.borrow_mut().insert(id.to_string(), node);
        }
    }

    /// Entries were deleted: read the index again.
    fn deleted(&self) {
        if let Some(index) = &self.index {
            index.replace(self.read_index());
        }
    }

    fn node(&self, id: &EntryId) -> Result<TreeID> {
        self.find(id).ok_or_else(|| DocError::Missing {
            collection: book_v3::ENTRIES,
            id: id.to_string(),
        })
    }

    fn parent(&self, parent: Option<&EntryId>) -> Result<TreeParentId> {
        Ok(match parent {
            Some(p) => TreeParentId::Node(self.node(p)?),
            None => TreeParentId::Root,
        })
    }

    /// Create a new entry at the end of `parent`'s children, with its switch
    /// set to `level`.
    pub fn create(
        &self,
        id: &EntryId,
        parent: Option<&EntryId>,
        title: &str,
        template: Option<&EntryTemplateId>,
        level: bool,
    ) -> Result<EntryWriterV3> {
        if self.find(id).is_some() {
            return Err(DocError::Missing {
                collection: book_v3::ENTRIES,
                id: format!("{id} already exists"),
            });
        }
        let p = self.parent(parent)?;
        self.tree.enable_fractional_index(0);
        let t = self.tree.create(p)?;
        self.made(id, t);
        let meta = self.tree.get_meta(t)?;
        meta.insert("id", id.as_str())?;
        meta.insert("title", title)?;
        set(&meta, "template", template)?;
        set(&meta, "level", level)?;
        Ok(EntryWriterV3 { map: meta })
    }

    /// Create a new entry at `index` among `parent`'s children, with its
    /// switch set to `level`.
    #[allow(clippy::too_many_arguments)]
    pub fn create_at(
        &self,
        id: &EntryId,
        parent: Option<&EntryId>,
        index: usize,
        title: &str,
        template: Option<&EntryTemplateId>,
        level: bool,
    ) -> Result<EntryWriterV3> {
        if self.find(id).is_some() {
            return Err(DocError::Missing {
                collection: book_v3::ENTRIES,
                id: format!("{id} already exists"),
            });
        }
        let p = self.parent(parent)?;
        self.tree.enable_fractional_index(0);
        let t = self.tree.create_at(p, index)?;
        self.made(id, t);
        let meta = self.tree.get_meta(t)?;
        meta.insert("id", id.as_str())?;
        meta.insert("title", title)?;
        set(&meta, "template", template)?;
        set(&meta, "level", level)?;
        Ok(EntryWriterV3 { map: meta })
    }

    /// Turn `id`'s switch off (`kernel-v5.md` §16 "关掉层级"): all live
    /// descendants in its residence subtree are trashed in place
    /// (`deleted_at = Some(deleted_at)`), while already-trashed entries keep
    /// their existing `deleted_at` and tree parent pointers stay untouched;
    /// then `level` is written `false` on `id`. Returns the newly trashed
    /// descendant IDs in preorder.
    pub fn switch_level_off(&self, id: &EntryId, deleted_at: Timestamp) -> Result<Vec<EntryId>> {
        let copies = self
            .view
            .tree_index(book_v3::ENTRIES)
            .remove(id.as_str())
            .filter(|c| !c.is_empty())
            .ok_or_else(|| DocError::Missing {
                collection: book_v3::ENTRIES,
                id: id.to_string(),
            })?;
        let mut visited_nodes: std::collections::HashSet<TreeID> = copies.iter().copied().collect();
        let mut trashed_set: std::collections::HashSet<EntryId> = std::collections::HashSet::new();
        let mut trashed: Vec<EntryId> = Vec::new();
        let mut stack: Vec<TreeID> = Vec::new();
        for copy in copies.iter().rev() {
            let children = self
                .tree
                .children(TreeParentId::Node(*copy))
                .unwrap_or_default();
            for c in children.into_iter().rev() {
                stack.push(c);
            }
        }
        while let Some(node) = stack.pop() {
            if !visited_nodes.insert(node) {
                continue;
            }
            let meta = self.tree.get_meta(node)?;
            let already_trashed = matches!(
                meta.get("deleted_at"),
                Some(loro::ValueOrContainer::Value(LoroValue::I64(_)))
            );
            if already_trashed {
                continue;
            }
            set(&meta, "deleted_at", Some(deleted_at))?;
            if let Some(loro::ValueOrContainer::Value(LoroValue::String(eid_str))) = meta.get("id")
                && let Ok(child_id) = EntryId::parse(&eid_str)
                && child_id != *id
                && trashed_set.insert(child_id.clone())
            {
                trashed.push(child_id);
            }
            let children = self
                .tree
                .children(TreeParentId::Node(node))
                .unwrap_or_default();
            for c in children.into_iter().rev() {
                stack.push(c);
            }
        }
        self.entry(id)?.level(false)?;
        Ok(trashed)
    }

    /// Reorder direct `LoroTree` children of `parent` (`None` = root) so the
    /// listed `order` appear at indices `0..order.len()` in that order.
    pub fn reorder_children(&self, parent: Option<&EntryId>, order: &[EntryId]) -> Result<()> {
        for (idx, cid) in order.iter().enumerate() {
            self.move_to_at(cid, parent, idx)?;
        }
        Ok(())
    }

    /// Open a writer on an existing entry's metadata.
    pub fn entry(&self, id: &EntryId) -> Result<EntryWriterV3> {
        let t = self.node(id)?;
        let meta = self.tree.get_meta(t)?;
        Ok(EntryWriterV3 { map: meta })
    }

    /// Move `id` to the end of `parent`'s children (`None` = root).
    pub fn move_to(&self, id: &EntryId, parent: Option<&EntryId>) -> Result<()> {
        let p = self.parent(parent)?;
        self.tree.enable_fractional_index(0);
        self.tree.mov(self.node(id)?, p)?;
        Ok(())
    }

    /// Move `id` to `index` among `parent`'s children (`None` = root).
    pub fn move_to_at(&self, id: &EntryId, parent: Option<&EntryId>, index: usize) -> Result<()> {
        let p = self.parent(parent)?;
        let node = self.node(id)?;
        // Replaying an identical import/current order must preserve its tree
        // coordinate. Loro mov_to at the same index can mint a new fraction.
        if self.tree.parent(node) == Some(p)
            && self
                .tree
                .children(p)
                .is_some_and(|children| children.get(index) == Some(&node))
        {
            return Ok(());
        }
        self.tree.enable_fractional_index(0);
        self.tree.mov_to(node, p, index)?;
        Ok(())
    }

    /// Move `id` immediately before sibling `before`.
    pub fn move_before(&self, id: &EntryId, before: &EntryId) -> Result<()> {
        self.tree.enable_fractional_index(0);
        self.tree.mov_before(self.node(id)?, self.node(before)?)?;
        Ok(())
    }

    /// Move `id` immediately after sibling `after`.
    pub fn move_after(&self, id: &EntryId, after: &EntryId) -> Result<()> {
        self.tree.enable_fractional_index(0);
        self.tree.mov_after(self.node(id)?, self.node(after)?)?;
        Ok(())
    }

    /// Permanently delete `id`, lifting its children up to its parent first.
    pub fn delete_keep_children(&self, id: &EntryId) -> Result<Option<EntryId>> {
        let f = forest(&self.tree);
        let Some(me) = f.iter().find(|n| n.id == id.as_str()) else {
            return Err(DocError::Missing {
                collection: book_v3::ENTRIES,
                id: id.to_string(),
            });
        };
        let parent_id = me.parent.as_deref().and_then(|p| EntryId::parse(p).ok());
        let target = match &parent_id {
            Some(p) => match f
                .iter()
                .find(|n| n.id == p.as_str())
                .and_then(|n| n.tree_ids.first())
            {
                Some(t) => TreeParentId::Node(*t),
                None => TreeParentId::Root,
            },
            None => TreeParentId::Root,
        };
        let copies = me.tree_ids.clone();
        self.tree.enable_fractional_index(0);
        for t in &copies {
            for c in self
                .tree
                .children(TreeParentId::Node(*t))
                .unwrap_or_default()
            {
                if !copies.contains(&c) {
                    self.tree.mov(c, target)?;
                }
            }
        }
        for t in &copies {
            if !self.tree.is_node_deleted(t).unwrap_or(true) {
                self.tree.delete(*t)?;
            }
        }
        self.prune_relations()?;
        Ok(parent_id)
    }

    /// Permanently delete `id` and its entire subtree from `entries`.
    pub fn purge_subtree(&self, id: &EntryId) -> Result<()> {
        let f = forest(&self.tree);
        let Some(me) = f.iter().find(|n| n.id == id.as_str()) else {
            return Err(DocError::Missing {
                collection: book_v3::ENTRIES,
                id: id.to_string(),
            });
        };
        for t in &me.tree_ids {
            if !self.tree.is_node_deleted(t).unwrap_or(true) {
                self.tree.delete(*t)?;
            }
        }
        self.prune_relations()
    }

    /// Permanently delete exactly `ids` (every stored copy of each) from
    /// `entries`: an entry living directly under one of them that is not
    /// among them first moves to `home` (`None`: the outermost), so nothing
    /// else goes with them (a tree node deleted takes what is under it).
    /// Then the relation rows are pruned (`REL-ROW-SIDES`). For
    /// `entry.purge`, whose `ids` are what left Recently Deleted together.
    pub fn purge_entries(
        &self,
        ids: &std::collections::BTreeSet<EntryId>,
        home: Option<&EntryId>,
    ) -> Result<()> {
        let f = forest(&self.tree);
        let gone: std::collections::HashSet<TreeID> = f
            .iter()
            .filter(|n| ids.iter().any(|id| id.as_str() == n.id))
            .flat_map(|n| n.tree_ids.iter().copied())
            .collect();
        let target = match home {
            Some(h) if !ids.contains(h) => self.parent(Some(h)).unwrap_or(TreeParentId::Root),
            _ => TreeParentId::Root,
        };
        self.tree.enable_fractional_index(0);
        let mut copies: Vec<TreeID> = gone.iter().copied().collect();
        copies.sort();
        for t in &copies {
            for c in self
                .tree
                .children(TreeParentId::Node(*t))
                .unwrap_or_default()
            {
                if !gone.contains(&c) {
                    self.tree.mov(c, target)?;
                }
            }
        }
        for t in &copies {
            if !self.tree.is_node_deleted(t).unwrap_or(true) {
                self.tree.delete(*t)?;
            }
        }
        self.prune_relations()
    }

    /// Take out of every row the members no longer stored at all, and the
    /// rows left without a stored entry on a side (`REL-ROW-SIDES`).
    fn prune_relations(&self) -> Result<()> {
        self.deleted();
        let (_, stored) = crate::catalog::read::forest_entry_status(&self.tree);
        let mut txn = BookTxnV3 { view: self.view };
        for row in self.view.relations_raw() {
            let survives = |side: &std::collections::BTreeSet<EntryId>| {
                side.iter().any(|entry| stored.contains(entry.as_str()))
            };
            if !survives(&row.left) || !survives(&row.right) {
                txn.purge(CollectionV3::Relations, row.id.as_str())?;
                continue;
            }
            for entry in row
                .left
                .union(&row.right)
                .filter(|entry| !stored.contains(entry.as_str()))
            {
                txn.relation_row(&row.id)?.remove_member(entry)?;
            }
        }
        Ok(())
    }
}

/// Writes one timeline view in `timeline_views`.
pub struct TimelineViewWriterV3 {
    map: LoroMap,
}

impl TimelineViewWriterV3 {
    /// Restore just the selected path after native/history/CAS preflight via
    /// `BookViewV3::timeline_field_restore_state`. No sibling record is replaced.
    pub fn restore_field(
        &self,
        field: &TimelineFieldV3,
        value: Option<&LoroValue>,
    ) -> Result<&Self> {
        let path = field.path();
        let mut map = self.map.clone();
        for key in &path[..path.len() - 1] {
            if value.is_none() && map.get(key.as_str()).is_none() {
                return Ok(self);
            }
            map = map.nested(key.as_str())?;
        }
        restore_raw_field(&map, path[path.len() - 1].as_str(), value)?;
        Ok(self)
    }

    /// What a record that is not there held when it went, put back as it was
    /// (still not there): a step taken back leaves nothing behind that the
    /// undo of an earlier step would take for a later write.
    pub fn restore_hidden(&self, field: &TimelineFieldV3, hidden: &LoroValue) -> Result<&Self> {
        self.restore_field(field, Some(hidden))?;
        self.restore_field(field, None)
    }

    /// Restore/delete one placement record; all other placements, lanes, pins
    /// and view fields are left alone. Preflight all views with the reader's
    /// `check_timeline_placement_write` before a multi-record mutation.
    pub fn restore_placement(&self, entry: &EntryId, value: Option<&LoroValue>) -> Result<&Self> {
        use loro::{Container, ValueOrContainer};
        let placements = match self.map.get("placements") {
            Some(ValueOrContainer::Container(Container::Map(map))) => map,
            None if value.is_none() => return Ok(self),
            None => self.map.nested("placements")?,
            _ => {
                return Err(DocError::NotInProfile(
                    "timeline placements are not a writable map",
                ));
            }
        };
        restore_raw_field(&placements, entry.as_str(), value)?;
        Ok(self)
    }
    pub fn name(&self, v: &str) -> Result<&Self> {
        set(&self.map, "name", v)?;
        Ok(self)
    }

    pub fn pos(&self, v: Option<&PosKey>) -> Result<&Self> {
        set(&self.map, "pos", v)?;
        Ok(self)
    }

    pub fn deleted_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "deleted_at", v)?;
        Ok(self)
    }

    /// The level the view binds (its lanes are what lives there,
    /// 2026-12-04); `None` binds nothing.
    pub fn level(&self, level: Option<&EntryId>) -> Result<&Self> {
        set(&self.map, "level", level)?;
        Ok(self)
    }

    pub fn put_placement(&self, entry: &EntryId, at: f64, span: Option<f64>) -> Result<&Self> {
        let placements = self.map.nested("placements")?;
        let p = placements.nested(entry.as_str())?;
        set(&p, "at", at)?;
        set(&p, "span", span.filter(|s| *s >= 0.0))?;
        Ok(self)
    }

    /// A placement's `at` alone: a card that makes way keeps its span, so
    /// another device's change of that span is not written over.
    pub fn move_placement(&self, entry: &EntryId, at: f64) -> Result<&Self> {
        let placements = self.map.nested("placements")?;
        set(&placements.nested(entry.as_str())?, "at", at)?;
        Ok(self)
    }

    pub fn remove_placement(&self, entry: &EntryId) -> Result<&Self> {
        let placements = self.map.nested("placements")?;
        if placements.get(entry.as_str()).is_some() {
            placements.delete(entry.as_str())?;
        }
        Ok(self)
    }

    pub fn put_pin(&self, pin: &TimelinePin) -> Result<&Self> {
        let pins = self.map.nested("pins")?;
        let p = pins.nested(pin.id.as_str())?;
        set(&p, "at", pin.at)?;
        set(&p, "span", pin.length())?;
        set(&p, "label", pin.label.as_str())?;
        set(&p, "color", pin.color.as_deref())?;
        set(&p, "row", pin.row.filter(|&r| r > 0).map(i64::from))?;
        set(&p, "entry", pin.entry.as_ref())?;
        Ok(self)
    }

    pub fn remove_pin(&self, id: &TimePinId) -> Result<&Self> {
        let pins = self.map.nested("pins")?;
        if pins.get(id.as_str()).is_some() {
            pins.delete(id.as_str())?;
        }
        Ok(self)
    }

    pub fn set_layer_name(&self, layer: u32, name: Option<&str>) -> Result<&Self> {
        let key = layer.to_string();
        let cleaned = name.map(str::trim).filter(|s| !s.is_empty());
        match cleaned {
            Some(label) => {
                let names = self.map.nested("layer_names")?;
                set(&names, &key, label)?;
            }
            None => {
                if let Some(loro::ValueOrContainer::Container(loro::Container::Map(names))) =
                    self.map.get("layer_names")
                    && names.get(&key).is_some()
                {
                    names.delete(&key)?;
                }
            }
        }
        Ok(self)
    }

    pub fn set_lane_hidden(&self, lane: &EntryId, hidden: bool) -> Result<&Self> {
        let key = lane.as_str();
        if hidden {
            let hidden_map = self.map.nested("hidden_lanes")?;
            set(&hidden_map, key, true)?;
        } else if let Some(loro::ValueOrContainer::Container(loro::Container::Map(hidden_map))) =
            self.map.get("hidden_lanes")
            && hidden_map.get(key).is_some()
        {
            hidden_map.delete(key)?;
        }
        Ok(self)
    }
}

/// Writes one v3 patch (`patches` map).
pub struct PatchWriterV3 {
    map: LoroMap,
}

impl PatchWriterV3 {
    pub fn entry(&self, v: &EntryId) -> Result<&Self> {
        set(&self.map, "entry", v)?;
        Ok(self)
    }

    pub fn module(&self, v: &ModuleId) -> Result<&Self> {
        set(&self.map, "module", v)?;
        Ok(self)
    }

    pub fn source_entry(&self, v: Option<&EntryId>) -> Result<&Self> {
        set(&self.map, "source_entry", v)?;
        Ok(self)
    }

    pub fn source_module(&self, v: Option<&ModuleId>) -> Result<&Self> {
        set(&self.map, "source_module", v)?;
        Ok(self)
    }

    pub fn source_block(&self, v: Option<&BlockId>) -> Result<&Self> {
        set(&self.map, "source_block", v)?;
        Ok(self)
    }

    pub fn source_text(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "source_text", v)?;
        Ok(self)
    }

    pub fn invalidated_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "invalidated_at", v)?;
        Ok(self)
    }

    pub fn title(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "title", v)?;
        Ok(self)
    }

    pub fn pos(&self, v: &PosKey) -> Result<&Self> {
        set(&self.map, "pos", v)?;
        Ok(self)
    }

    pub fn anchor(&self, a: Option<&Anchor>) -> Result<&Self> {
        put_anchor(&self.map, "anchor", a)?;
        Ok(self)
    }

    pub fn body(&self, s: &str) -> Result<&Self> {
        set_text(&self.map, "body", s)?;
        Ok(self)
    }
}

/// Writes one v3 relation type (`relation_types` map).
pub struct RelationTypeWriterV3 {
    map: LoroMap,
}

impl RelationTypeWriterV3 {
    pub fn name(&self, name: &str) -> Result<&Self> {
        set(&self.map, "name", name.trim())?;
        set(
            &self.map,
            "normalized_name",
            normalize_relation_type_name(name),
        )?;
        Ok(self)
    }

    pub fn description(&self, value: &LinkedText) -> Result<&Self> {
        super::linked_text::write(&self.map, "description", value)?;
        Ok(self)
    }

    pub fn direction(&self, direction: RelationDirection) -> Result<&Self> {
        let value = match direction {
            RelationDirection::Directed => "directed",
            RelationDirection::Symmetric => "symmetric",
        };
        set(&self.map, "direction", value)?;
        Ok(self)
    }

    pub fn created_at(&self, time: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "created_at", time)?;
        Ok(self)
    }
}

/// Each entry owns its map key. Concurrent additions of two distinct entries
/// merge, and adding the same entry to opposite sides still gives it one side.
pub struct RelationRowWriter {
    map: LoroMap,
}

impl RelationRowWriter {
    pub fn relation_type(&self, relation: &RelationTypeId) -> Result<&Self> {
        set(&self.map, "type", relation)?;
        Ok(self)
    }

    pub fn member(&self, side: RelationSide, entry: &EntryId) -> Result<&Self> {
        let value = match side {
            RelationSide::Left => "left",
            RelationSide::Right => "right",
        };
        self.map.nested("members")?.insert(entry.as_str(), value)?;
        Ok(self)
    }

    pub fn remove_member(&self, entry: &EntryId) -> Result<&Self> {
        let members = self.map.nested("members")?;
        if members.get(entry.as_str()).is_some() {
            members.delete(entry.as_str())?;
        }
        Ok(self)
    }

    pub fn created_at(&self, time: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "created_at", time)?;
        Ok(self)
    }
}

/// Writes one folder of the asset library (`asset_folders.<id>`).
pub struct AssetFolderWriter {
    pub(crate) map: LoroMap,
}

impl AssetFolderWriter {
    pub fn name(&self, v: &str) -> Result<&Self> {
        set(&self.map, "name", v)?;
        Ok(self)
    }

    pub fn parent(&self, v: Option<&AssetFolderId>) -> Result<&Self> {
        set(&self.map, "parent", v)?;
        Ok(self)
    }

    pub fn pos(&self, v: Option<&PosKey>) -> Result<&Self> {
        set(&self.map, "pos", v)?;
        Ok(self)
    }

    pub fn deleted_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "deleted_at", v)?;
        Ok(self)
    }

    /// The folder whose trashing took this one to Recently Deleted.
    pub fn trashed_with(&self, v: Option<&AssetFolderId>) -> Result<&Self> {
        set(&self.map, "trashed_with", v)?;
        Ok(self)
    }
}

/// Writes one comment (`comments` map, schema v5).
pub struct CommentWriterV3 {
    pub(crate) map: LoroMap,
}

impl CommentWriterV3 {
    pub fn origin(&self, v: &CommentOrigin) -> Result<&Self> {
        set(&self.map, "origin", v)?;
        Ok(self)
    }

    pub fn target(&self, t: Option<&EntityRef>) -> Result<&Self> {
        set_ref(&self.map, "target_kind", "target", t)?;
        Ok(self)
    }

    pub fn module(&self, m: Option<&ModuleId>) -> Result<&Self> {
        set(&self.map, "module", m)?;
        Ok(self)
    }

    pub fn part(&self, p: Option<&CommentPart>) -> Result<&Self> {
        match p {
            Some(p) => self.map.insert("part", comment_part_to_loro(p))?,
            None => set(&self.map, "part", None::<&str>)?,
        }
        Ok(self)
    }

    pub fn target_block(&self, v: Option<&BlockId>) -> Result<&Self> {
        set(&self.map, "target_block", v)?;
        Ok(self)
    }

    pub fn author_kind(&self, v: &CommentAuthorKind) -> Result<&Self> {
        set(&self.map, "author_kind", v)?;
        Ok(self)
    }

    pub fn author(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "author", v)?;
        Ok(self)
    }

    pub fn author_name(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "author_name", v)?;
        Ok(self)
    }

    pub fn status(&self, v: &CommentStatus) -> Result<&Self> {
        set(&self.map, "status", v)?;
        Ok(self)
    }

    pub fn source(&self, v: &CommentSource) -> Result<&Self> {
        set(&self.map, "source", v)?;
        Ok(self)
    }

    pub fn metadata(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "metadata", v)?;
        Ok(self)
    }

    pub fn quote(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "quote", v)?;
        Ok(self)
    }

    pub fn agent_conversation(&self, v: Option<&str>) -> Result<&Self> {
        set(&self.map, "agent_conversation", v)?;
        Ok(self)
    }

    pub fn resolved_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "resolved_at", v)?;
        Ok(self)
    }

    pub fn created_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "created_at", v)?;
        Ok(self)
    }

    pub fn updated_at(&self, v: Option<Timestamp>) -> Result<&Self> {
        set(&self.map, "updated_at", v)?;
        Ok(self)
    }

    pub fn snapshots(&self, snaps: &[BlockSnapshot]) -> Result<&Self> {
        let list: Vec<LoroValue> = snaps
            .iter()
            .map(|s| {
                let mut m: Vec<(String, LoroValue)> = vec![("text".into(), s.text.as_str().into())];
                if let Some(b) = &s.block {
                    m.push(("block".into(), b.as_str().into()));
                }
                LoroValue::Map(m.into())
            })
            .collect();
        self.map.insert("snapshots", LoroValue::List(list.into()))?;
        Ok(self)
    }

    pub fn anchor(&self, a: Option<&Anchor>) -> Result<&Self> {
        put_anchor(&self.map, "anchor", a)?;
        Ok(self)
    }

    pub fn body(&self, text: &str) -> Result<&Self> {
        self.linked_body(&LinkedText::plain(text))
    }

    pub fn linked_body(&self, body: &LinkedText) -> Result<&Self> {
        super::linked_text::write(&self.map, "body", body)?;
        Ok(self)
    }

    pub fn rich_body(&self, body: &RichText) -> Result<&Self> {
        super::linked_text::write_rich(&self.map, "body", body)?;
        Ok(self)
    }

    /// Whether a TODO marker's comment takes the words of its line. It does
    /// from its seed on, until somebody writes other words in the comment.
    pub fn follows_line(&self, v: bool) -> Result<&Self> {
        set(&self.map, "follows_line", v)?;
        Ok(self)
    }
}

fn projection_origin(kind: &ProjectionKind) -> CommentOrigin {
    match kind {
        ProjectionKind::Marker => CommentOrigin::Marker,
        ProjectionKind::NoteTask => CommentOrigin::Task,
        ProjectionKind::Other(o) => CommentOrigin::parse(o),
    }
}

fn projection_target_v3(doc: &DocId) -> Result<(EntityRef, Option<ModuleId>)> {
    match doc {
        DocId::Body(b) => Ok((
            EntityRef::new(EntityKind::Entry, b.entry().as_str()),
            Some(b.module().clone()),
        )),
        _ => Err(DocError::NotInProfile(
            "a comment projected from a document that is not body:",
        )),
    }
}

fn write_todo_v3(
    w: &CommentWriterV3,
    kind: &ProjectionKind,
    doc: &DocId,
    block: &BlockId,
    task: &LinkedText,
) -> Result<()> {
    let (target, module) = projection_target_v3(doc)?;
    let origin = projection_origin(kind);
    w.origin(&origin)?
        .target(Some(&target))?
        .module(module.as_ref())?
        .target_block(Some(block))?
        .status(&CommentStatus::Open)?;
    set(&w.map, "projection", kind)?;
    set(&w.map, "projection_block", block)?;
    if *kind == ProjectionKind::Marker {
        w.follows_line(true)?;
    }
    super::linked_text::seed_projection(&w.map, task)?;
    Ok(())
}

fn write_default_lines_v3(grid: &LoroMap, entry: &EntryId, module: &ModuleId) -> Result<()> {
    for (key, ids) in [
        (
            "rows",
            (1..=PLOT_DEFAULT_LINES)
                .map(|n| PlotRowId::default_for_entry(entry, module, n).to_string())
                .collect::<Vec<_>>(),
        ),
        (
            "cols",
            (1..=PLOT_DEFAULT_LINES)
                .map(|n| PlotColId::default_for_entry(entry, module, n).to_string())
                .collect(),
        ),
    ] {
        let lines = grid.nested(key)?;
        let mut pos = PosKey::first();
        for (i, id) in ids.iter().enumerate() {
            if i > 0 {
                pos = pos.after();
            }
            lines.nested(id)?.insert("pos", pos.as_str())?;
        }
    }
    Ok(())
}

impl<'a> BookTxnV3<'a> {
    pub fn view(&self) -> BookViewV3<'a> {
        self.view
    }

    pub(crate) fn entity(&self, root: &str, id: &str) -> Result<LoroMap> {
        self.view.doc.get_map(root).nested(id)
    }

    fn import_seed(&self, key: &str, write: impl FnOnce(&LoroDoc) -> Result<()>) -> Result<()> {
        let seed = LoroDoc::new();
        crate::schema::configure(&seed);
        let doc_id = DocId::Book(self.view.book.clone()).to_string();
        seed.set_peer_id(seed_peer(&doc_id, key))?;
        write(&seed)?;
        seed.commit_with(CommitOptions::new().timestamp(0));
        let bytes = seed.export(ExportMode::all_updates())?;
        self.view.doc.import(&bytes)?;
        Ok(())
    }

    fn detached_entity(&self, root: &str, id: &str) -> Option<LoroMap> {
        let parent = ContainerID::new_root(root, ContainerType::Map);
        self.view
            .doc
            .try_get_map(ContainerID::new_mergeable(&parent, id, ContainerType::Map))
    }

    fn never_written(&self, root: &str, id: &str) -> bool {
        self.detached_entity(root, id).is_none_or(|m| m.is_empty())
    }

    pub fn meta(&mut self) -> MetaWriterV3 {
        MetaWriterV3 {
            map: self.view.doc.get_map(book_v3::META),
        }
    }

    pub fn project(&mut self) -> ProjectWriterV3 {
        ProjectWriterV3 {
            map: self.view.doc.get_map(book_v3::PROJECT),
        }
    }

    pub fn template(&mut self, id: &EntryTemplateId) -> Result<TemplateWriterV3> {
        Ok(TemplateWriterV3 {
            map: self.entity(book_v3::TEMPLATES, id.as_str())?,
        })
    }

    pub fn entries(&mut self) -> EntriesTreeWriterV3<'a> {
        EntriesTreeWriterV3 {
            view: self.view,
            tree: self.view.tree(book_v3::ENTRIES),
            index: None,
        }
    }

    /// Add or update a membership `(host, member)` in `memberships`.
    pub fn put_membership(
        &mut self,
        host: &EntryId,
        member: &EntryId,
        pos: Option<&PosKey>,
        created_at: Option<Timestamp>,
    ) -> Result<()> {
        let key = Membership::key(host, member);
        let m = self.entity(book_v3::MEMBERSHIPS, &key)?;
        set(&m, "pos", pos)?;
        set(&m, "created_at", created_at)?;
        Ok(())
    }

    /// Remove a membership `(host, member)` from `memberships`.
    pub fn remove_membership(&mut self, host: &EntryId, member: &EntryId) -> Result<()> {
        let key = Membership::key(host, member);
        let m = self.view.doc.get_map(book_v3::MEMBERSHIPS);
        if m.get(&key).is_some() {
            m.delete(&key)?;
        }
        Ok(())
    }

    /// Restore only one original membership record (including unknown data).
    pub fn restore_membership_snapshot(
        &mut self,
        host: &EntryId,
        member: &EntryId,
        old: Option<&EntrySnapshotV3>,
    ) -> Result<()> {
        restore_raw_field(
            &self.view.doc.get_map(book_v3::MEMBERSHIPS),
            &Membership::key(host, member),
            old.map(|s| &s.value),
        )
    }

    /// Restore only the `pos` field of an existing membership `(host, member)`
    /// without touching `created_at` or unknown fields.
    pub fn restore_membership_pos(
        &mut self,
        host: &EntryId,
        member: &EntryId,
        value: Option<&LoroValue>,
    ) -> Result<()> {
        use loro::{Container, ValueOrContainer};
        let key = Membership::key(host, member);
        let root = self.view.doc.get_map(book_v3::MEMBERSHIPS);
        let map = match root.get(&key) {
            Some(ValueOrContainer::Container(Container::Map(m))) => m,
            None if value.is_none() => return Ok(()),
            None => root.nested(&key)?,
            _ => {
                return Err(DocError::NotInProfile(
                    "membership record is not a writable map",
                ));
            }
        };
        restore_raw_field(&map, "pos", value)
    }

    pub fn timeline_view(&mut self, id: &TimelineViewId) -> Result<TimelineViewWriterV3> {
        Ok(TimelineViewWriterV3 {
            map: self.entity(book_v3::TIMELINE_VIEWS, id.as_str())?,
        })
    }

    pub fn patch(&mut self, id: &PatchId) -> Result<PatchWriterV3> {
        Ok(PatchWriterV3 {
            map: self.entity(book_v3::PATCHES, id.as_str())?,
        })
    }

    pub fn plot_grid(&mut self, entry: &EntryId, module: &ModuleId) -> Result<PlotGridWriter> {
        let key = PlotGridV3::key(entry, module);
        Ok(PlotGridWriter {
            map: self.entity(book_v3::PLOT_GRIDS, &key)?,
        })
    }

    /// Create `(entry, module)`'s plot grid with 3 default rows and 3 default
    /// columns as a deterministic seed change.
    pub fn create_plot_grid(
        &mut self,
        entry: &EntryId,
        module: &ModuleId,
    ) -> Result<PlotGridWriter> {
        let grid_key = PlotGridV3::key(entry, module);
        let live = self
            .view
            .doc
            .get_map(book_v3::PLOT_GRIDS)
            .get(&grid_key)
            .is_some();
        if !live && self.never_written(book_v3::PLOT_GRIDS, &grid_key) {
            let seed_key = format!("{PLOT_GRID_SEED_V3}\0{grid_key}\0{PLOT_DEFAULT_LINES}");
            self.import_seed(&seed_key, |seed| {
                let grid = seed.get_map(book_v3::PLOT_GRIDS).nested(&grid_key)?;
                write_default_lines_v3(&grid, entry, module)
            })?;
        }
        self.plot_grid(entry, module)
    }

    pub fn relation_type(&mut self, id: &RelationTypeId) -> Result<RelationTypeWriterV3> {
        Ok(RelationTypeWriterV3 {
            map: self.entity(book_v3::RELATION_TYPES, id.as_str())?,
        })
    }

    pub fn relation_row(&mut self, id: &RelationId) -> Result<RelationRowWriter> {
        Ok(RelationRowWriter {
            map: self.entity(book_v3::RELATIONS, id.as_str())?,
        })
    }

    /// What a merge can leave of the relation rows, cleaned by the next
    /// relation write (`REL-ROW-SIDES`): members whose entry was purged on
    /// another device while this one added them, and rows a side of which
    /// has no stored entry left (two devices each removing the last ones).
    /// Readers already skip both; members in Recently Deleted stay.
    pub fn prune_relation_rows(&mut self) -> Result<()> {
        self.entries().prune_relations()
    }

    /// Start row `id` afresh for `relation`: a row taken out earlier brings
    /// its old container state back with the same key, so every member it
    /// still holds is removed before members are written. What a later
    /// version of the App stored on it comes back with it.
    pub fn fresh_relation_row(
        &mut self,
        id: &RelationId,
        relation: &RelationTypeId,
        time: Option<Timestamp>,
    ) -> Result<RelationRowWriter> {
        let rows = self.view.doc.get_map(book_v3::RELATIONS);
        let row = RelationRowWriter {
            map: rows.ensure_mergeable_map(id.as_str())?,
        };
        row.relation_type(relation)?.created_at(time)?;
        let members = row.map.nested("members")?;
        for key in members.keys().collect::<Vec<_>>() {
            members.delete(key.as_str())?;
        }
        Ok(row)
    }

    /// Add one pair using the shared placement rules. The caller supplies
    /// a fresh row id for the case where neither side has a reusable row.
    pub fn put_relation_pair(
        &mut self,
        relation: &RelationTypeId,
        rows: &[RelationRow],
        direction: RelationDirection,
        pair: (&EntryId, &EntryId),
        id: &RelationId,
        time: Option<Timestamp>,
    ) -> Result<(RelationId, bool)> {
        let (left, right) = pair;
        match plan_relation_pair(rows, direction, left, right) {
            PairPlacement::Existing(id) => Ok((id, true)),
            PairPlacement::Add(id, side, entry) => {
                self.relation_row(&id)?.member(side, &entry)?;
                Ok((id, false))
            }
            PairPlacement::NewRow => {
                self.relation_row(id)?
                    .relation_type(relation)?
                    .member(RelationSide::Left, left)?
                    .member(RelationSide::Right, right)?
                    .created_at(time)?;
                Ok((id.clone(), false))
            }
        }
    }

    pub fn comment(&mut self, id: &CommentId) -> Result<CommentWriterV3> {
        Ok(CommentWriterV3 {
            map: self.entity(book_v3::COMMENTS, id.as_str())?,
        })
    }

    /// Project a TODO from a marker or task line in `doc` (`body:<entry>/<module>`
    /// or `material:<id>`) as a deterministic seed change.
    pub fn project_todo(
        &mut self,
        kind: &ProjectionKind,
        doc: &DocId,
        block: &BlockId,
        task: &LinkedText,
    ) -> Result<(CommentId, CommentWriterV3)> {
        projection_target_v3(doc)?;
        let id = CommentId::for_projection(kind, doc, block);
        let live = self
            .view
            .doc
            .get_map(book_v3::COMMENTS)
            .get(id.as_str())
            .is_some();
        if !live {
            if self.never_written(book_v3::COMMENTS, id.as_str()) {
                let body = serde_json::to_string(task).expect("linked text serializes");
                let seed = match kind {
                    ProjectionKind::Marker => MARKER_SEED_V3,
                    _ => TODO_SEED_V3,
                };
                let key = format!("{seed}\0{id}\0{doc}\0{block}\0{body}");
                self.import_seed(&key, |seed| {
                    let map = seed.get_map(book_v3::COMMENTS).nested(id.as_str())?;
                    write_todo_v3(&CommentWriterV3 { map }, kind, doc, block, task)
                })?;
            }
            let seeded = self
                .detached_entity(book_v3::COMMENTS, id.as_str())
                .is_some_and(|m| m.get("projection").is_some())
                && self
                    .view
                    .doc
                    .get_map(book_v3::COMMENTS)
                    .get(id.as_str())
                    .is_some();
            if !seeded {
                let w = self.comment(&id)?;
                let stale: Vec<String> = w
                    .map
                    .keys()
                    .map(|k| k.to_string())
                    .filter(|k| !TODO_SEED_KEYS_V3.contains(&k.as_str()))
                    .collect();
                for k in &stale {
                    w.map.delete(k)?;
                }
                write_todo_v3(&w, kind, doc, block, task)?;
            }
        }
        Ok((id.clone(), self.comment(&id)?))
    }

    /// Write a projected comment as ordinary changes (for deterministic imports).
    pub fn projected_todo(
        &mut self,
        kind: &ProjectionKind,
        doc: &DocId,
        block: &BlockId,
    ) -> Result<(CommentId, CommentWriterV3)> {
        let (target, module) = projection_target_v3(doc)?;
        let origin = projection_origin(kind);
        let id = CommentId::for_projection(kind, doc, block);
        let w = self.comment(&id)?;
        w.origin(&origin)?
            .target(Some(&target))?
            .module(module.as_ref())?
            .target_block(Some(block))?;
        set(&w.map, "projection", kind)?;
        set(&w.map, "projection_block", block)?;
        Ok((id, w))
    }

    /// A folder of the asset library (`asset_folders`).
    pub fn asset_folder(&mut self, id: &AssetFolderId) -> Result<AssetFolderWriter> {
        Ok(AssetFolderWriter {
            map: self.entity(book_v3::ASSET_FOLDERS, id.as_str())?,
        })
    }

    pub fn put_asset(&mut self, a: &Asset) -> Result<()> {
        crate::catalog::write::CatalogTxn {
            view: crate::catalog::read::CatalogView { doc: self.view.doc },
        }
        .put_asset(a)
    }

    pub fn asset(&mut self, id: &AssetId) -> Result<crate::catalog::write::AssetWriter> {
        crate::catalog::write::CatalogTxn {
            view: crate::catalog::read::CatalogView { doc: self.view.doc },
        }
        .asset(id)
    }

    pub fn memory(&mut self, id: &MemoryId) -> Result<MemoryWriter> {
        crate::catalog::write::CatalogTxn {
            view: crate::catalog::read::CatalogView { doc: self.view.doc },
        }
        .memory(id)
    }

    pub fn put_fact(&mut self, e: &KvEntry) -> Result<()> {
        crate::catalog::write::CatalogTxn {
            view: crate::catalog::read::CatalogView { doc: self.view.doc },
        }
        .put_fact(e)
    }

    pub fn remove_fact(&mut self, id: &KvEntryId) -> Result<()> {
        crate::catalog::write::CatalogTxn {
            view: crate::catalog::read::CatalogView { doc: self.view.doc },
        }
        .remove_fact(id)
    }

    /// Restore an entry's metadata (`title`, `mark`, `template`, `level`,
    /// `auto_link`, `primary`, timestamps, `overrides`, `fields`, all
    /// `kv:<module_id>` / `media:<module_id>` tables and its custom module
    /// values `module:<module_id>`) from `old`
    /// (`BookViewV3::entry_snapshot`).
    pub fn restore_entry(&mut self, id: &EntryId, old: &EntrySnapshotV3) -> Result<()> {
        let w = match self.entries().entry(id) {
            Ok(w) => w,
            Err(_) => self.entries().create(id, None, "", None, false)?,
        };
        w.restore(old)
    }

    /// Restore raw entry metadata and owned records from a historical view of
    /// this document. Applies scoped CRDT diffs, preserving container types,
    /// unknown nested data and rich-text attributes. Never restores shared
    /// templates, other entries or timeline views. The caller validates tree
    /// placement and record ownership first; parent/order remain its plan.
    pub fn restore_entry_owned_at(&mut self, id: &EntryId, old: &BookViewV3<'_>) -> Result<()> {
        self.restore_entry_owned_at_except(id, old, &Default::default(), false)
    }

    /// [`Self::restore_entry_owned_at`], leaving some of it as it is now:
    /// the owned records `keep` names (by collection and key; neither side's
    /// value is written) and, with `keep_primary`, the entry's `primary`.
    /// For a point whose memberships or primary host name an entry the book
    /// no longer has at all (S2, 作者 2026-11-24).
    pub fn restore_entry_owned_at_except(
        &mut self,
        id: &EntryId,
        old: &BookViewV3<'_>,
        keep: &std::collections::BTreeSet<(CollectionV3, String)>,
        keep_primary: bool,
    ) -> Result<()> {
        use loro::{
            ContainerTrait, ValueOrContainer,
            event::{Diff, DiffBatch},
        };
        use std::collections::{BTreeMap, BTreeSet, HashSet};
        let mut ancestors = HashSet::new();
        let mut metadata = HashSet::new();
        let mut selected: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for view in [self.view, *old] {
            let node = view
                .tree_index(book_v3::ENTRIES)
                .get(id.as_str())
                .and_then(|nodes| nodes.first().copied())
                .ok_or_else(|| DocError::Missing {
                    collection: book_v3::ENTRIES,
                    id: id.to_string(),
                })?;
            let meta = view.doc.get_tree(book_v3::ENTRIES).get_meta(node)?.id();
            ancestors.insert(meta.clone());
            metadata.insert(meta);
            for (collection, rows) in view.entry_owned_records(id) {
                for key in rows.keys() {
                    if keep.contains(&(collection, key.clone())) {
                        continue;
                    }
                    selected
                        .entry(collection.root().to_owned())
                        .or_default()
                        .insert(key.clone());
                }
            }
        }
        for view in [self.view, *old] {
            for (root, keys) in &selected {
                let map = view.doc.get_map(root.as_str());
                for key in keys {
                    if let Some(ValueOrContainer::Container(c)) = map.get(key) {
                        ancestors.insert(c.id());
                    }
                }
            }
        }
        let diff = self
            .view
            .doc
            .diff(&self.view.doc.oplog_frontiers(), &old.doc.state_frontiers())?;
        let mut scoped = DiffBatch::default();
        scoped.set_full_state(diff.is_full_state());
        for (cid, change) in diff.iter() {
            if let ContainerID::Root { name, .. } = cid
                && let Some(keys) = selected.get(name.as_str())
            {
                if let Diff::Map(mut map) = change.clone() {
                    map.updated.retain(|key, _| keys.contains(key.as_ref()));
                    if !map.updated.is_empty() {
                        scoped
                            .push(cid.clone(), Diff::Map(map))
                            .expect("unique diff container");
                    }
                }
                continue;
            }
            let belongs = ancestors.contains(cid)
                || [self.view.doc, old.doc].iter().any(|doc| {
                    doc.get_path_to_container(cid).is_some_and(|path| {
                        path.iter().any(|(parent, _)| ancestors.contains(parent))
                    })
                });
            if belongs {
                if matches!(change, Diff::Unknown) {
                    return Err(DocError::NotInProfile(
                        "history contains an unsupported CRDT container",
                    ));
                }
                let mut change = change.clone();
                if keep_primary
                    && metadata.contains(cid)
                    && let Diff::Map(map) = &mut change
                {
                    map.updated
                        .retain(|key, _| AsRef::<str>::as_ref(key) != "primary");
                    if map.updated.is_empty() {
                        continue;
                    }
                }
                scoped
                    .push(cid.clone(), change)
                    .expect("unique diff container");
            }
        }
        self.view.doc.apply_diff(scoped)?;
        Ok(())
    }

    /// Restore selected shared records from their real historical containers.
    /// A detached replay validates the entire diff and raw state before the
    /// live document changes; deep-value reconstruction would flatten future
    /// fields, atomic maps, rich text and list identities.
    pub fn restore_shared_records_at(
        &mut self,
        records: &[(CollectionV3, String)],
        old: &BookViewV3<'_>,
    ) -> Result<()> {
        use loro::{
            Container, ContainerTrait, ValueOrContainer,
            event::{Diff, DiffBatch},
        };
        use std::collections::{BTreeMap, BTreeSet, HashSet};
        let mut selected: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        let mut ancestors = HashSet::new();
        for (collection, id) in records {
            if !matches!(
                collection,
                CollectionV3::Facts
                    | CollectionV3::Memory
                    | CollectionV3::Relations
                    | CollectionV3::RelationTypes
                    | CollectionV3::Comments
                    | CollectionV3::Assets
            ) {
                return Err(DocError::NotInProfile("not a shared history record"));
            }
            selected.entry(collection.root()).or_default().insert(id);
            for view in [self.view, *old] {
                match view.doc.get_map(collection.root()).get(id) {
                    Some(ValueOrContainer::Container(Container::Map(map))) => {
                        ancestors.insert(map.id());
                    }
                    None => {}
                    Some(_) => {
                        return Err(DocError::NotInProfile("shared history record is not a map"));
                    }
                }
            }
        }
        let diff = self
            .view
            .doc
            .diff(&self.view.doc.oplog_frontiers(), &old.doc.state_frontiers())?;
        let mut scoped = DiffBatch::default();
        scoped.set_full_state(diff.is_full_state());
        for (cid, change) in diff.iter() {
            if let ContainerID::Root { name, .. } = cid
                && let Some(keys) = selected.get(name.as_str())
            {
                if let Diff::Map(mut map) = change.clone() {
                    map.updated.retain(|key, _| keys.contains(key.as_ref()));
                    if !map.updated.is_empty() {
                        scoped
                            .push(cid.clone(), Diff::Map(map))
                            .expect("unique diff container");
                    }
                }
                continue;
            }
            if ancestors.contains(cid)
                || [self.view.doc, old.doc].iter().any(|doc| {
                    doc.get_path_to_container(cid).is_some_and(|path| {
                        path.iter().any(|(parent, _)| ancestors.contains(parent))
                    })
                })
            {
                if matches!(change, Diff::Unknown) {
                    return Err(DocError::NotInProfile(
                        "shared history contains an unsupported CRDT container",
                    ));
                }
                scoped
                    .push(cid.clone(), change.clone())
                    .expect("unique diff container");
            }
        }
        // Applying a tree diff can allocate new node identities. Verify the
        // real result on a detached copy, never after a partial live write.
        let probe = loro::LoroDoc::new();
        crate::schema::configure(&probe);
        probe.import(&self.view.doc.export(loro::ExportMode::Snapshot)?)?;
        probe.apply_diff(scoped.clone())?;
        for (collection, id) in records {
            let raw = |doc: &loro::LoroDoc| {
                doc.get_map(collection.root())
                    .get(id)
                    .map(super::raw::raw_value)
            };
            if raw(&probe) != raw(old.doc) {
                return Err(DocError::NotInProfile(
                    "shared history cannot preserve retained container identities",
                ));
            }
        }
        self.view.doc.apply_diff(scoped)?;
        Ok(())
    }

    /// Restore one structural v3 record, keeping mergeable nested map identities.
    pub fn restore_map_snapshot(
        &mut self,
        collection: CollectionV3,
        id: &str,
        old: Option<&EntrySnapshotV3>,
    ) -> Result<()> {
        if collection == CollectionV3::Project
            && let Some(sub_key) = id.strip_prefix("book/")
        {
            let root = self.view.doc.get_map(book_v3::PROJECT);
            let Some(loro::ValueOrContainer::Container(loro::Container::Map(book_map))) =
                root.get("book")
            else {
                return Ok(());
            };
            if let Some(old) = old {
                book_map.insert(sub_key, old.value.clone())?;
            } else if book_map.get(sub_key).is_some() {
                book_map.delete(sub_key)?;
            }
            return Ok(());
        }
        if collection == CollectionV3::Project
            && let Some(tab_id) = id.strip_prefix("tabs/")
        {
            let tabs = self.view.doc.get_map(book_v3::PROJECT).nested("tabs")?;
            if let Some(old) = old {
                let LoroValue::Map(want) = &old.value else {
                    return Err(DocError::NotInProfile("snapshot is not a map"));
                };
                let map = tabs.nested(tab_id)?;
                sync_record_with_values(&map, want, None, &["mount"])?;
            } else if tabs.get(tab_id).is_some() {
                tabs.delete(tab_id)?;
            }
            return Ok(());
        }
        if !matches!(
            collection,
            CollectionV3::Project
                | CollectionV3::Templates
                | CollectionV3::Memberships
                | CollectionV3::TimelineViews
                | CollectionV3::Patches
                | CollectionV3::PlotGrids
                | CollectionV3::Relations
                | CollectionV3::Assets
                | CollectionV3::AssetFolders
        ) {
            return Err(DocError::NotInProfile("not a structural v3 map"));
        }
        let root = self.view.doc.get_map(collection.root());
        if let Some(old) = old {
            let LoroValue::Map(want) = &old.value else {
                return Err(DocError::NotInProfile("snapshot is not a map"));
            };
            let map = root.nested(id)?;
            sync_record_with_values(
                &map,
                want,
                match collection {
                    CollectionV3::Patches => Some("body"),
                    _ => None,
                },
                match collection {
                    CollectionV3::Project if id == "book" => &["root"],
                    _ => &[],
                },
            )?;
        } else if root.get(id).is_some() {
            root.delete(id)?;
        }
        Ok(())
    }

    pub fn restore_fields(
        &mut self,
        collection: CollectionV3,
        id: &str,
        old: &EntitySnapshot,
        keys: &[&str],
    ) -> Result<()> {
        if !matches!(
            collection,
            CollectionV3::RelationTypes
                | CollectionV3::Relations
                | CollectionV3::Comments
                | CollectionV3::Assets
                | CollectionV3::Memory
        ) {
            return Err(DocError::NotInProfile("restore of a tree or meta"));
        }
        crate::catalog::write::CatalogTxn {
            view: crate::catalog::read::CatalogView { doc: self.view.doc },
        }
        .restore_fields(collection.root(), id, old, keys)
    }

    pub fn purge(&mut self, collection: CollectionV3, id: &str) -> Result<()> {
        if collection.is_tree() || collection == CollectionV3::Meta {
            return Err(DocError::NotInProfile("purge of a tree or meta"));
        }
        let m = self.view.doc.get_map(collection.root());
        if m.get(id).is_some() {
            m.delete(id)?;
        }
        Ok(())
    }

    /// Carry out [`BookViewV3::repair_plan`].
    pub fn apply_repair(&mut self, plan: &RepairPlanV3) -> Result<()> {
        let entries = self.entries();
        for entry in &plan.rescued {
            let home = entries.parent(entry.home.as_ref())?;
            entries.tree.enable_fractional_index(0);
            entries.tree.mov(entry.node, home)?;
        }
        for entry in &plan.gone {
            entries.tree.delete(entry.node)?;
        }
        if !plan.gone.is_empty() {
            entries.prune_relations()?;
        }
        Ok(())
    }
}

/// The map under `key`, when it is there.
fn nested_of(parent: &LoroMap, key: &str) -> Option<LoroMap> {
    match parent.get(key) {
        Some(loro::ValueOrContainer::Container(loro::Container::Map(map))) => Some(map),
        _ => None,
    }
}

/// The version restored has no map under `key`: the one there is emptied and
/// stays ([`empty`]). Anything else under it is taken away.
fn empty_nested(parent: &LoroMap, key: &str) -> Result<()> {
    match nested_of(parent, key) {
        Some(map) => empty(&map)?,
        None if parent.get(key).is_some() => parent.delete(key)?,
        None => {}
    }
    Ok(())
}

fn sync_nested_map(sub: &LoroMap, want: &loro::LoroMapValue) -> Result<()> {
    sync_record(sub, want, None)
}

// History explicitly replaces this selected field, not its parent record.
// Keep supported map containers editable and retain historical leaf values.
// Callers must preflight actual selected containers before snapshotting: deep
// values alone cannot preserve unknown rich text or list container identities.
// A different current value kind must not cause a failure halfway through a
// multi-field restore; replacing that selected value is the requested edit.
fn restore_raw_field(parent: &LoroMap, key: &str, value: Option<&LoroValue>) -> Result<()> {
    use loro::{Container, ValueOrContainer};
    match value {
        Some(LoroValue::Map(want)) => {
            let map = match parent.get(key) {
                Some(ValueOrContainer::Container(Container::Map(map))) => map,
                old => {
                    if old.is_some() {
                        parent.delete(key)?;
                    }
                    parent.nested(key)?
                }
            };
            let keys: Vec<_> = map.keys().map(|k| k.to_string()).collect();
            for key in keys {
                if !want.contains_key(&key) {
                    map.delete(&key)?;
                }
            }
            for (key, value) in want.iter() {
                restore_raw_field(&map, key, Some(value))?;
            }
        }
        Some(value) => parent.insert(key, value.clone())?,
        None if parent.get(key).is_some() => parent.delete(key)?,
        None => {}
    }
    Ok(())
}

fn sync_record(sub: &LoroMap, want: &loro::LoroMapValue, text_key: Option<&str>) -> Result<()> {
    sync_record_with_values(sub, want, text_key, &[])
}

fn sync_record_with_values(
    sub: &LoroMap,
    want: &loro::LoroMapValue,
    text_key: Option<&str>,
    value_keys: &[&str],
) -> Result<()> {
    let have: Vec<String> = sub.keys().map(|k| k.to_string()).collect();
    for k in have {
        if !want.contains_key(&k) {
            sub.delete(&k)?;
        }
    }
    for (k, v) in want.iter() {
        // A region is an atomic value; anchors and structural child records
        // retain their mergeable map containers.
        if value_keys.contains(&k.as_str()) {
            sub.insert(k, v.clone())?;
            continue;
        }
        if text_key == Some(k.as_str())
            && let LoroValue::String(text) = v
        {
            set_text(sub, k, text)?;
            continue;
        }
        match v {
            LoroValue::Map(entry) => {
                // Only use a mergeable sub-map for kv rows (`{key, value, pos}`);
                // tagged FieldValues (`{"t": ..., "v": ...}`) and `allow` lists
                // are stored as plain LoroValue::Map values.
                if entry.contains_key("t") && entry.contains_key("v") {
                    sub.insert(k, v.clone())?;
                } else {
                    let e = sub.nested(k)?;
                    sync_nested_map(&e, entry)?;
                }
            }
            v => sub.insert(k, v.clone())?,
        }
    }
    Ok(())
}
