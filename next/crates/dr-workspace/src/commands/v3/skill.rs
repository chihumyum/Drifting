//! Imported Skills (`docs/rust-rewrite/skills.md`): one library document
//! each (`skill:<id>`), kept the way my modules are (`custom_module`), and a
//! switch per book (`project.skills_off`).
//!
//! `skill.{list, get, import, update, remove, restore, export, set_on}` (§6).
//! The whole family is the author's: the Agent's book tools close it (it
//! reads Skills with its own `read_skill`), and every write refuses an Agent
//! actor. Names are unique among the Skills not removed (§7 「名字不重复」):
//! an import or a rename that would repeat one answers `same_name` and keeps
//! nothing. A new Skill is on in every book; a book stores only the ones it
//! turned off.

mod source;

use super::*;
use crate::Workspace;
use dr_doc::skill::{BorrowedSkillDoc, SkillInfo};
use dr_model::skill::{SkillValue, validate_skill_value};
use dr_store::OpenDoc;

pub use source::{
    SkillRefusal, SkillRefusalReason, folder_name, read_skill_source, skill_md, skill_zip,
    skill_zip_filename,
};

pub(crate) fn register(r: &mut Registry) {
    r.add::<SkillList>()
        .add::<SkillGet>()
        .add::<SkillImport>()
        .add::<SkillUpdate>()
        .add::<SkillRemove>()
        .add::<SkillRestore>()
        .add::<SkillExport>()
        .add::<SkillSetOn>();
}

/// The store's kind of a Skill document.
pub const DOC_KIND: &str = dr_store::index::DOC_KIND_SKILL;

/// Whether a store event is a change to the Skills (a `skill:<id>` document
/// written or added, here or by sync): what lists them reads again.
pub fn is_skill_store_event(event: &dr_store::StoreEvent) -> bool {
    match event {
        dr_store::StoreEvent::Doc(ev) => ev.doc_id.starts_with("skill:"),
        dr_store::StoreEvent::Local(c) => {
            matches!(c.table.as_str(), "doc" | "purged_doc") && c.key.starts_with("skill:")
        }
    }
}

fn doc_id(id: &SkillId) -> String {
    DocId::Skill(id.clone()).to_string()
}

/// One Skill as its document keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSkill {
    pub id: SkillId,
    pub info: SkillInfo,
    pub value: SkillValue,
}

impl StoredSkill {
    fn removed(&self) -> bool {
        self.info.removed_at.is_some()
    }
}

/// Skill `id`, removed or not: `None` when the library has no such Skill.
pub fn stored(ws: &Workspace, id: &SkillId) -> Result<Option<StoredSkill>> {
    let doc = doc_id(id);
    let lib = ws.library();
    if lib.doc_info(&doc)?.is_none() {
        return Ok(None);
    }
    let raw = lib.load_copy(&doc)?;
    let borrowed = BorrowedSkillDoc::new(&raw, id)?;
    let view = borrowed.view();
    let Some(info) = view.info() else {
        return Ok(None);
    };
    let value = view.value().map_err(|e| WsError::invalid(e.to_string()))?;
    Ok(Some(StoredSkill {
        id: id.clone(),
        info,
        value,
    }))
}

/// Every Skill not removed, the newest first. A document this build cannot
/// read is left out (and logged).
pub fn library(ws: &Workspace) -> Result<Vec<StoredSkill>> {
    let mut out = Vec::new();
    for d in ws.library().docs(None, Some(DOC_KIND))? {
        let Some(id) = d
            .doc_id
            .strip_prefix("skill:")
            .and_then(|raw| SkillId::parse(raw).ok())
        else {
            continue;
        };
        match stored(ws, &id) {
            Ok(Some(skill)) if !skill.removed() => out.push(skill),
            Ok(_) => {}
            Err(e) => log::warn!("skill {id} cannot be read: {e}"),
        }
    }
    out.sort_by(|a, b| {
        b.info
            .created_at
            .cmp(&a.info.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(out)
}

/// The Skills `book` turned off.
pub fn off_in(ws: &Workspace, book: &BookId) -> Result<BTreeSet<SkillId>> {
    let id = book.clone();
    ws.read_book_v3(book.as_str(), move |doc, _| {
        Ok(dr_doc::v3::BorrowedBookV3::new(doc, &id)?
            .view()
            .skills_off())
    })
}

/// The Skills on in `book`, the newest first: what the Agent sees there.
pub fn skills_on(ws: &Workspace, book: &BookId) -> Result<Vec<StoredSkill>> {
    let off = off_in(ws, book)?;
    Ok(library(ws)?
        .into_iter()
        .filter(|s| !off.contains(&s.id))
        .collect())
}

/// Write `value` with `info` as Skill `id`'s record (a new document when
/// `create`).
fn store(
    ws: &Workspace,
    actor: &crate::Actor,
    id: &SkillId,
    create: bool,
    info: SkillInfo,
    value: &SkillValue,
) -> Result<()> {
    validate_skill_value(value).map_err(|e| WsError::invalid(e.to_string()))?;
    let lib = ws.library();
    let handle = if create {
        let g = dr_doc::skill::genesis(id);
        let genesis = move |d: &loro::LoroDoc| {
            if let Err(e) = d.import(&g) {
                log::error!("skill genesis: {e}");
            }
        };
        lib.open_doc(
            &doc_id(id),
            OpenDoc::CreateIfMissing {
                kind: DOC_KIND,
                book_id: None,
                genesis: &genesis,
            },
        )?
    } else {
        lib.open_doc(&doc_id(id), OpenDoc::Existing)?
    };
    let (write_id, write_value) = (id.clone(), value.clone());
    let agent = actor.agent_write(&format!("skill: {}", value.name));
    let r = crate::holder::write(&handle, actor.store_origin(), agent, move |doc| {
        BorrowedSkillDoc::new(doc, &write_id)?
            .txn()
            .save(&info, &write_value)
            .map_err(|e| WsError::invalid(e.to_string()))
    });
    handle.close();
    r
}

fn authors_own(cx: &Cx<'_>, name: &str) -> Result<()> {
    if matches!(cx.actor(), crate::Actor::Agent { .. }) {
        return Err(WsError::invalid(format!("{name} is the author's own")));
    }
    Ok(())
}

/// One Skill, as lists show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The attached text files, by path.
    pub files: Vec<String>,
    /// The files that did not come in, by path.
    pub left_out: Vec<String>,
    pub created_at: i64,
    pub updated_at: i64,
    /// Whether it is on in the book `skill.list` was asked about; absent
    /// when no book was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
}

impl SkillSummary {
    fn of(s: &StoredSkill, on: Option<bool>) -> Self {
        Self {
            id: s.id.to_string(),
            name: s.value.name.clone(),
            description: s.value.description.clone(),
            files: s.value.files.iter().map(|f| f.path.clone()).collect(),
            left_out: s.value.left_out.clone(),
            created_at: s.info.created_at.0,
            updated_at: s.info.updated_at.0,
            on,
        }
    }
}

/// The Skill not removed whose name is `name`, other than `except`.
fn same_name(ws: &Workspace, name: &str, except: Option<&SkillId>) -> Result<Option<StoredSkill>> {
    Ok(library(ws)?
        .into_iter()
        .find(|s| s.value.name == name && Some(&s.id) != except))
}

/// `name`, or `<name> 2`, `<name> 3`, …: the first no Skill has.
fn free_name(ws: &Workspace, name: &str) -> Result<String> {
    let taken: BTreeSet<String> = library(ws)?.into_iter().map(|s| s.value.name).collect();
    if !taken.contains(name) {
        return Ok(name.to_owned());
    }
    Ok((2..)
        .map(|n| format!("{name} {n}"))
        .find(|candidate| !taken.contains(candidate))
        .expect("an unused number"))
}

// ---- queries ----------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct ListIn {
    /// A book: each Skill then says whether it is on there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
}

op! {
    SkillList = "skill.list", Read, Shared,
    "List the imported Skills (not removed), the newest first; with a book, whether each is on in it.",
    fn(cx, input: ListIn) -> Vec<SkillSummary> {
        let ws = cx.workspace();
        let off = match &input.book {
            Some(book) => Some(off_in(ws, &pid("book", book)?)?),
            None => None,
        };
        Ok(library(ws)?
            .iter()
            .map(|s| SkillSummary::of(s, off.as_ref().map(|off| !off.contains(&s.id))))
            .collect())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SkillIn {
    pub skill: String,
}

/// One Skill, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkillDetail {
    pub id: String,
    pub value: SkillValue,
    pub created_at: i64,
    pub updated_at: i64,
    /// Set while it is removed (`skill.restore` brings it back).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed_at: Option<i64>,
}

fn need(ws: &Workspace, raw: &str) -> Result<StoredSkill> {
    let id: SkillId = pid("skill", raw)?;
    stored(ws, &id)?.ok_or_else(|| WsError::not_found("skill", raw))
}

op! {
    SkillGet = "skill.get", Read, Shared,
    "Read one imported Skill whole: name, description, body, attached files and the paths left out (a removed one too).",
    fn(cx, input: SkillIn) -> SkillDetail {
        let s = need(cx.workspace(), &input.skill)?;
        Ok(SkillDetail {
            id: s.id.to_string(),
            created_at: s.info.created_at.0,
            updated_at: s.info.updated_at.0,
            removed_at: s.info.removed_at.map(|t| t.0),
            value: s.value,
        })
    }
}

// ---- import -----------------------------------------------------------------

/// What to do when an imported Skill has a name a Skill already has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnSameName {
    /// 「替换」: the existing Skill takes the new value and keeps its id, so
    /// every book's switch for it stays.
    Replace,
    /// 「都留着」: the new one is stored as `<name> 2` (then 3, …).
    KeepBoth,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ImportIn {
    /// A folder or a `.zip` (or a `SKILL.md` in its folder).
    pub path: String,
    /// The book the import starts from: the Skill in the answer then says
    /// whether it is on there (a new Skill is on in every book; one replaced
    /// keeps each book's switch).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book: Option<String>,
    /// Left out: a name already taken answers `same_name` and stores nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_same_name: Option<OnSameName>,
}

/// What `skill.import` did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ImportOutcome {
    /// Stored (new, or over the Skill of the same name).
    Imported { skill: SkillSummary },
    /// A Skill already has this name; nothing stored. Ask, then import again
    /// with `on_same_name`.
    SameName { existing: SkillSummary },
    /// Not a Skill; nothing stored.
    Refused {
        reason: SkillRefusalReason,
        source: String,
    },
}

op! {
    SkillImport = "skill.import", Write, Library,
    "Import a Skill from a folder or a .zip (SKILL.md and its text files; other files are listed, not kept). It is on in every book.",
    fn(cx, input: ImportIn) -> ImportOutcome {
        authors_own(cx, "skill.import")?;
        let book: Option<BookId> = input.book.as_deref().map(|b| pid("book", b)).transpose()?;
        let mut value = match read_skill_source(std::path::Path::new(&input.path)) {
            Ok(value) => value,
            Err(SkillRefusal { reason, source }) => {
                cx.undo_nothing();
                return Ok(ImportOutcome::Refused { reason, source });
            }
        };
        let ws = cx.workspace();
        let on = |id: &SkillId| -> Result<Option<bool>> {
            Ok(match &book {
                Some(book) => Some(!off_in(ws, book)?.contains(id)),
                None => None,
            })
        };
        let existing = same_name(ws, &value.name, None)?;
        let ts = now();
        let (id, info, create) = match (existing, input.on_same_name) {
            (Some(existing), None) => {
                cx.undo_nothing();
                return Ok(ImportOutcome::SameName {
                    existing: SkillSummary::of(&existing, on(&existing.id)?),
                });
            }
            (Some(existing), Some(OnSameName::Replace)) => {
                let info = SkillInfo { updated_at: ts, removed_at: None, ..existing.info };
                (existing.id, info, false)
            }
            (Some(_), Some(OnSameName::KeepBoth)) => {
                value.name = free_name(ws, &value.name)?;
                (SkillId::new_v7(), SkillInfo { created_at: ts, updated_at: ts, removed_at: None }, true)
            }
            (None, _) => {
                (SkillId::new_v7(), SkillInfo { created_at: ts, updated_at: ts, removed_at: None }, true)
            }
        };
        store(ws, cx.actor(), &id, create, info, &value)?;
        cx.irreversible();
        let action = if create { EffectAction::Created } else { EffectAction::Updated };
        cx.effect(action, "skill", id.as_str(), Some(&value.name));
        let on = on(&id)?;
        Ok(ImportOutcome::Imported {
            skill: SkillSummary::of(&StoredSkill { id, info, value }, on),
        })
    }
}

// ---- edit, remove, restore --------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct UpdateIn {
    pub skill: String,
    /// Left out: kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// What `skill.update` did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum UpdateOutcome {
    Saved {
        skill: SkillSummary,
    },
    /// Another Skill has the new name: nothing saved.
    SameName {
        existing: SkillSummary,
    },
}

op! {
    SkillUpdate = "skill.update", Write, Library,
    "Change an imported Skill's name, description or body; a name another Skill has is not saved.",
    fn(cx, input: UpdateIn) -> UpdateOutcome {
        authors_own(cx, "skill.update")?;
        let ws = cx.workspace();
        let old = need(ws, &input.skill)?;
        let mut value = old.value.clone();
        if let Some(name) = &input.name {
            value.name = name.trim().to_owned();
        }
        if let Some(description) = &input.description {
            value.description = description.trim().to_owned();
        }
        if let Some(body) = &input.body {
            value.body = body.clone();
        }
        validate_skill_value(&value).map_err(|e| WsError::invalid(e.to_string()))?;
        if value == old.value {
            cx.undo_nothing();
            return Ok(UpdateOutcome::Saved { skill: SkillSummary::of(&old, None) });
        }
        if value.name != old.value.name
            && let Some(existing) = same_name(ws, &value.name, Some(&old.id))?
        {
            cx.undo_nothing();
            return Ok(UpdateOutcome::SameName { existing: SkillSummary::of(&existing, None) });
        }
        let info = SkillInfo { updated_at: now(), ..old.info };
        store(ws, cx.actor(), &old.id, false, info, &value)?;
        cx.undo_with(Invocation::new(
            "skill.update",
            UpdateIn {
                skill: old.id.to_string(),
                name: Some(old.value.name.clone()),
                description: Some(old.value.description.clone()),
                body: Some(old.value.body.clone()),
            },
        ));
        cx.effect(EffectAction::Updated, "skill", old.id.as_str(), Some(&value.name));
        Ok(UpdateOutcome::Saved {
            skill: SkillSummary::of(&StoredSkill { id: old.id, info, value }, None),
        })
    }
}

op! {
    SkillRemove = "skill.remove", Write, Library,
    "Remove an imported Skill: lists, books and the Agent no longer see it; skill.restore brings it back as it was.",
    fn(cx, input: SkillIn) -> Done {
        authors_own(cx, "skill.remove")?;
        let ws = cx.workspace();
        let s = need(ws, &input.skill)?;
        if s.removed() {
            cx.undo_nothing();
            return Ok(Done { id: input.skill });
        }
        let ts = now();
        let info = SkillInfo { updated_at: ts, removed_at: Some(ts), ..s.info };
        store(ws, cx.actor(), &s.id, false, info, &s.value)?;
        cx.undo_with(Invocation::new("skill.restore", SkillIn { skill: s.id.to_string() }));
        cx.effect(EffectAction::Trashed, "skill", s.id.as_str(), Some(&s.value.name));
        Ok(Done { id: s.id.to_string() })
    }
}

op! {
    SkillRestore = "skill.restore", Write, Library,
    "Bring a removed Skill back with its name, text and every book's switch; if another Skill took its name meanwhile, it comes back as \"<name> 2\".",
    fn(cx, input: SkillIn) -> SkillSummary {
        authors_own(cx, "skill.restore")?;
        let ws = cx.workspace();
        let mut s = need(ws, &input.skill)?;
        if !s.removed() {
            cx.undo_nothing();
            return Ok(SkillSummary::of(&s, None));
        }
        s.value.name = free_name(ws, &s.value.name)?;
        s.info = SkillInfo { updated_at: now(), removed_at: None, ..s.info };
        store(ws, cx.actor(), &s.id, false, s.info, &s.value)?;
        cx.undo_with(Invocation::new("skill.remove", SkillIn { skill: s.id.to_string() }));
        cx.effect(EffectAction::Restored, "skill", s.id.as_str(), Some(&s.value.name));
        Ok(SkillSummary::of(&s, None))
    }
}

// ---- export -----------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ExportIn {
    pub skill: String,
    /// The `.zip` to write (`skill_zip_filename` suggests its name).
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExportOut {
    pub id: String,
    pub name: String,
    pub path: String,
    pub bytes: u64,
}

op! {
    SkillExport = "skill.export", Read, Shared,
    "Write an imported Skill to a .zip: <name>/SKILL.md with its name and description, and its attached files (not the ones left out).",
    fn(cx, input: ExportIn) -> ExportOut {
        authors_own(cx, "skill.export")?;
        let s = need(cx.workspace(), &input.skill)?;
        let bytes = skill_zip(&s.value).map_err(|e| WsError::invalid(e.to_string()))?;
        super::project_template::write_file_atomic(std::path::Path::new(&input.path), &bytes)?;
        Ok(ExportOut {
            id: s.id.to_string(),
            name: s.value.name,
            path: input.path,
            bytes: bytes.len() as u64,
        })
    }
}

// ---- a book's switch --------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SetOnIn {
    pub book: String,
    pub skill: String,
    pub on: bool,
}

op! {
    SkillSetOn = "skill.set_on", Write, Book,
    "Turn an imported Skill on or off in this book (a new Skill is on in every book).",
    fn(cx, input: SetOnIn) -> Done {
        authors_own(cx, "skill.set_on")?;
        let slot = cx.book_v3(&input.book)?;
        let s = need(cx.workspace(), &input.skill)?;
        if s.removed() {
            return Err(WsError::not_found("skill", &input.skill));
        }
        let was_on = !slot.reader_v3.view().skills_off().contains(&s.id);
        if was_on == input.on {
            cx.undo_nothing();
            return Ok(Done { id: input.skill });
        }
        let (id, on) = (s.id.clone(), input.on);
        cx.write_book_v3(&slot, Replaces::nothing(), move |txn| {
            txn.project().skill_on(&id, on)?;
            Ok(())
        })?;
        cx.undo_with(Invocation::new(
            "skill.set_on",
            SetOnIn { book: input.book.clone(), skill: input.skill.clone(), on: was_on },
        ));
        cx.effect(EffectAction::Updated, "skill", s.id.as_str(), Some(&s.value.name));
        Ok(Done { id: input.skill })
    }
}
