use super::entry::ParagraphLook;
use super::*;
use dr_model::shared::KvEntry;
pub(crate) fn register(r: &mut Registry) {
    r.add::<ModuleList>()
        .add::<ModuleRead>()
        .add::<FieldSet>()
        .add::<KvPut>()
        .add::<KvEdit>()
        .add::<KvRemove>()
        .add::<MediaPut>()
        .add::<MediaRemove>()
        .add::<MediaArrange>()
        .add::<ProseRead>()
        .add::<ProseSet>()
        .add::<ProseReplace>()
        .add::<ProseDocument>();
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct In {
    pub book: String,
    pub entry: String,
    pub module: String,
}
pub(super) fn selected(
    cx: &Cx<'_>,
    v: &BookViewV3<'_>,
    i: &In,
) -> Result<(m::Entry, m::ModuleSpec)> {
    let e = written_entry(cx, v, &i.entry)?;
    let t = e
        .effective_template(&v.templates_map())
        .cloned()
        .ok_or_else(|| WsError::not_found("entry template", &i.entry))?;
    let module = t
        .modules
        .into_iter()
        .find(|m| m.id.as_str() == i.module)
        .ok_or_else(|| WsError::not_found("module", &i.module))?;
    Ok((e, module))
}
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Summary {
    pub id: String,
    pub definition: Option<types::ModuleSpec>,
    pub retained: bool,
    pub prose_doc: Option<String>,
}
fn modules(cx: &Cx<'_>, s: &BookSlot, e: &m::Entry) -> Result<Vec<Summary>> {
    let v = s.reader_v3.view();
    let templates = v.templates_map();
    let active = e
        .effective_template(&templates)
        .map(|t| t.modules.clone())
        .unwrap_or_default();
    let mut ids: BTreeSet<ModuleId> = active
        .iter()
        .map(|m| m.id.clone())
        .chain(e.fields.keys().cloned())
        .chain(e.kv.keys().cloned())
        .chain(e.media.keys().cloned())
        .collect();
    ids.extend(
        v.patches()
            .iter()
            .filter(|p| p.entry == e.id)
            .map(|p| p.module.clone()),
    );
    ids.extend(
        v.plot_grids()
            .iter()
            .filter(|g| g.entry == e.id)
            .map(|g| g.module.clone()),
    );
    let mut prose = BTreeMap::new();
    for info in cx.workspace().library().docs(Some(s.book.as_str()), None)? {
        if let Ok(DocId::Body(body)) = DocId::parse(&info.doc_id)
            && body.entry() == &e.id
        {
            ids.insert(body.module().clone());
            prose.insert(body.module().clone(), info.doc_id);
        }
    }
    ids.into_iter()
        .map(|id| {
            let definition = active.iter().find(|m| m.id == id).cloned();
            let retained = definition.is_none();
            Ok(Summary {
                id: id.to_string(),
                definition: definition.map(convert).transpose()?,
                retained,
                prose_doc: prose.remove(&id),
            })
        })
        .collect()
}
op! {
    ModuleList="module.list",Read,Shared,"List an entry's current and retained modules and their registered prose documents.",fn(cx,input:EntityIn)->Vec<Summary> {
        let s = cx.book_v3(&input.book)?;
        let e = live(&s.reader_v3.view(), &input.id)?;
        modules(cx, &s, &e)
    }
}
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct Data {
    pub module: Summary,
    pub fields: BTreeMap<String, types::FieldValue>,
    /// Image fields whose file is in Recently Deleted or not in the book
    /// (shown as placeholders; the values stay).
    pub missing_files: Vec<String>,
    pub kv: Vec<types::KvEntry>,
    pub media: Vec<types::MediaItem>,
    /// A `media` module: how this entry lays its files out (its own choice,
    /// else its template's, else `featured`), and whether it is its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrangement: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub own_arrangement: bool,
    pub patches: Vec<content::Patch>,
    pub grid: Option<content::Grid>,
    /// A `children` module (`下面的条目`) of an entry whose switch is on:
    /// what lies below it, as `entry.get` gives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below: Option<Box<types::Below>>,
}
op! {
    ModuleRead="module.read",Read,Shared,"Read a current or retained module and its structured content; a children module reads what lies below the entry.",fn(cx,input:In)->Data {
        read(cx, input)
    }
}
fn read(cx: &Cx<'_>, input: In) -> Result<Data> {
    let s = cx.book_v3(&input.book)?;
    let v = s.reader_v3.view();
    let e = live(&v, &input.entry)?;
    let summary = modules(cx, &s, &e)?
        .into_iter()
        .find(|m| m.id == input.module)
        .ok_or_else(|| WsError::not_found("module", &input.module))?;
    let id: ModuleId = pid("module", &input.module)?;
    let definition: Option<m::ModuleSpec> = summary.definition.clone().map(convert).transpose()?;
    let files = super::entry::Files::of(&v);
    let grid = if let Some(g) = v.plot_grid(&e.id, &id) {
        Some(content::grid_value(g))
    } else {
        definition
            .as_ref()
            .filter(|m| m.kind == m::ModuleKind::PlotGrid)
            .map(|m| content::grid(&v, &e.id, m))
    };
    let templates = v.templates_map();
    let mut below = match definition.as_ref().map(|m| &m.kind) {
        Some(m::ModuleKind::Children) if e.is_level() => {
            super::entry::below(&v.structure_snapshot(), &e.id)
        }
        Some(m::ModuleKind::Members) if e.accepts_members(&templates) => {
            super::entry::below(&v.structure_snapshot(), &e.id)
        }
        _ => None,
    };
    if let Some(b) = &mut below {
        for child in b.children.iter_mut().flatten() {
            super::entry::mark_missing_media(child, &files);
        }
        for member in b.members.iter_mut().flatten() {
            super::entry::mark_missing_media(member, &files);
        }
    }
    let mut media: Vec<types::MediaItem> = e
        .media
        .get(&id)
        .map(|items| items.iter().map(Into::into).collect())
        .unwrap_or_default();
    for item in &mut media {
        item.missing = !files.live.contains(&item.asset);
    }
    let fields: BTreeMap<String, types::FieldValue> =
        convert(e.fields.get(&id).cloned().unwrap_or_default())?;
    let missing_files = files.missing_fields(
        e.template.as_ref().map(|t| t.as_str()),
        id.as_str(),
        &fields,
    );
    let is_media = definition
        .as_ref()
        .is_some_and(|m| m.kind == m::ModuleKind::Media);
    let arrangement = is_media.then(|| e.media_arrangement(&id, &templates).as_str().to_owned());
    let own_arrangement = is_media && e.arrangements.contains_key(&id);
    Ok(Data {
        module: summary,
        fields,
        missing_files,
        arrangement,
        own_arrangement,
        kv: convert(e.kv.get(&id).cloned().unwrap_or_default())?,
        media,
        patches: convert(v.patches_of(&e.id, &id))?,
        grid,
        below,
    })
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct FieldIn {
    #[serde(flatten)]
    pub target: In,
    pub field: String,
    pub value: types::FieldValue,
}
pub(super) fn field_ok(v: &BookViewV3<'_>, def: &m::FieldDef, value: &m::FieldValue) -> Result<()> {
    use m::{FieldType as T, FieldValue as V};
    if matches!(value, V::Null) {
        return Ok(());
    }
    let valid = match (&def.field_type, value) {
        (T::Text | T::LongText, V::Text(_)) => true,
        (T::Date, V::Text(s)) => s.is_ascii() && dr_model::Day::parse(s).is_some(),
        (T::Number, V::Number(n)) => n.is_finite(),
        (T::Toggle, V::Bool(_)) => true,
        (T::Select, V::Text(s)) => def.options.contains(s),
        (T::MultiSelect, V::List(xs)) => xs.iter().all(|s| def.options.contains(s)),
        (T::Aliases, V::List(_)) => true,
        (T::EntityRef, V::Text(s)) => v.entry_raw(&pid("entry", s)?).is_some_and(|e| {
            !e.is_trashed()
                && def
                    .target_template
                    .as_ref()
                    .is_none_or(|t| e.template.as_ref() == Some(t))
        }),
        (T::Image, V::Text(s)) => v.assets().iter().any(|a| a.id.as_str() == s),
        _ => false,
    };
    if valid {
        Ok(())
    } else {
        Err(WsError::invalid(format!(
            "value does not match field {}",
            def.id
        )))
    }
}
op! {
    FieldSet="module.set_field",Write,Book,"Set or clear a typed field value in an entry's fields module.",fn(cx,input:FieldIn)->Done {
        let s = cx.book_v3(&input.target.book)?;
        let v = s.reader_v3.view();
        let (mut e, module) = selected(cx, &v, &input.target)?;
        if module.kind != m::ModuleKind::Fields {
            return Err(WsError::invalid("module is not fields"));
        }
        let def = module
            .config
            .defs
            .iter()
            .find(|d| d.id == input.field)
            .ok_or_else(|| WsError::not_found("field", &input.field))?;
        let value: m::FieldValue = convert(input.value)?;
        field_ok(&v, def, &value)?;
        let fields = e.fields.entry(module.id.clone()).or_default();
        if value == m::FieldValue::Null {
            fields.remove(&input.field);
        } else {
            fields.insert(input.field.clone(), value.clone());
        }
        // Only an alias field is a name the structural checks read.
        if def.field_type == m::FieldType::Aliases
            || module.config.aliases_field.as_deref() == Some(input.field.as_str())
        {
            let before = v.graph();
            let mut after = before.clone();
            if let Some(h) = after.entries.get_mut(&e.id) {
                h.fields = e.fields.clone();
            }
            changes_ok(&before, &after)?;
        }
        let id = e.id.clone();
        let field = rec(CollectionV3::Entries, &id).at(["fields", module.id.as_str(), &input.field]);
        let (_, at) = cx.write_book_v3(&s, Replaces::records([field]), move |t| {
            t.entries().entry(&e.id)?.set_field(
                &module.id,
                &input.field,
                if value == m::FieldValue::Null {
                    None
                } else {
                    Some(&value)
                },
            )?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
/// One row of a key/value module, inside its entry's record.
fn kv_row(entry: &EntryId, module: &ModuleId, row: &str) -> dr_doc::v3::RecordKeyV3 {
    rec(CollectionV3::Entries, entry).at([format!("kv:{module}"), row.to_owned()])
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct KvPutIn {
    #[serde(flatten)]
    pub target: In,
    pub row: types::KvEntry,
}
op! {
    KvPut="module.put_kv",Write,Book,"Add or update an ordered key/value row in a module.",fn(cx,input:KvPutIn)->Done {
        let s = cx.book_v3(&input.target.book)?;
        let (e, module) = selected(cx, &s.reader_v3.view(), &input.target)?;
        if module.kind != m::ModuleKind::KeyValue {
            return Err(WsError::invalid("module is not key/value"));
        }
        let row: KvEntry = convert(input.row)?;
        let id = e.id.clone();
        let replaced = kv_row(&id, &module.id, row.id.as_str());
        let (_, at) = cx.write_book_v3(&s, Replaces::records([replaced]), move |t| {
            t.entries().entry(&e.id)?.put_kv(&module.id, &row)?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct KvEditIn {
    #[serde(flatten)]
    pub target: In,
    pub row: String,
    /// Omit to leave the key as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Omit to leave the value as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}
op! {
    KvEdit="module.edit_kv",Write,Book,"Change the key or the value of one key/value row of a module, leaving what is not named as it is.",fn(cx,input:KvEditIn)->types::KvEntry {
        edit_kv(cx, input)
    }
}
fn edit_kv(cx: &Cx<'_>, input: KvEditIn) -> Result<types::KvEntry> {
    let s = cx.book_v3(&input.target.book)?;
    let (e, module) = selected(cx, &s.reader_v3.view(), &input.target)?;
    if module.kind != m::ModuleKind::KeyValue {
        return Err(WsError::invalid("module is not key/value"));
    }
    let row: KvEntryId = pid("row", &input.row)?;
    let id = e.id.clone();
    let named = [
        ("key", input.key.is_some()),
        ("value", input.value.is_some()),
    ];
    let replaced = Replaces::records(
        named
            .iter()
            .filter(|(_, named)| *named)
            .map(|(field, _)| kv_row(&id, &module.id, row.as_str()).at([*field])),
    );
    let (saved, at) = cx.write_book_v3(&s, replaced, move |t| {
        // Read and written in one job: what is not named, and the row's
        // place, keep whatever they hold now.
        let mut stored = t
            .view()
            .entry_raw(&e.id)
            .and_then(|e| e.kv.get(&module.id).cloned())
            .unwrap_or_default()
            .into_iter()
            .find(|r| r.id == row)
            .ok_or_else(|| WsError::not_found("row", row.as_str()))?;
        if let Some(key) = input.key {
            stored.key = key;
        }
        if let Some(value) = input.value {
            stored.value = value;
        }
        t.entries().entry(&e.id)?.put_kv(&module.id, &stored)?;
        Ok(stored)
    })?;
    if named.iter().any(|(_, named)| *named) {
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
    } else {
        cx.undo_nothing();
    }
    convert(saved)
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct KvRemoveIn {
    #[serde(flatten)]
    pub target: In,
    pub row: String,
}
op! {
    KvRemove="module.remove_kv",Write,Book,"Remove a key/value row from a module.",fn(cx,input:KvRemoveIn)->Done {
        let s = cx.book_v3(&input.target.book)?;
        let (e, module) = selected(cx, &s.reader_v3.view(), &input.target)?;
        if module.kind != m::ModuleKind::KeyValue {
            return Err(WsError::invalid("module is not key/value"));
        }
        let row: KvEntryId = pid("row", &input.row)?;
        let id = e.id.clone();
        let replaced = kv_row(&id, &module.id, row.as_str());
        let (_, at) = cx.write_book_v3(&s, Replaces::records([replaced]), move |t| {
            t.entries().entry(&e.id)?.remove_kv(&module.id, &row)?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
/// One item of a media module, inside its entry's record.
fn media_item(entry: &EntryId, module: &ModuleId, item: &str) -> dr_doc::v3::RecordKeyV3 {
    rec(CollectionV3::Entries, entry).at([format!("media:{module}"), item.to_owned()])
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MediaPutIn {
    #[serde(flatten)]
    pub target: In,
    pub item: types::MediaItem,
}
op! {
    MediaPut="module.put_media",Write,Book,"Add or update an ordered file item in an entry's media module.",fn(cx,input:MediaPutIn)->Done {
        let s = cx.book_v3(&input.target.book)?;
        let v = s.reader_v3.view();
        let (e, module) = selected(cx, &v, &input.target)?;
        if module.kind != m::ModuleKind::Media {
            return Err(WsError::invalid("module is not media"));
        }
        let item: m::MediaItem = convert(input.item)?;
        if !v.assets().iter().any(|a| a.id == item.asset) {
            return Err(WsError::not_found("asset", item.asset.as_str()));
        }
        // A file sits in a media module once (`MEDIA-ASSET-ONCE`).
        m::check_media_asset_once(e.media.get(&module.id).map(Vec::as_slice).unwrap_or(&[]), &item)?;
        let id = e.id.clone();
        let replaced = media_item(&id, &module.id, item.id.as_str());
        let (_, at) = cx.write_book_v3(&s, Replaces::records([replaced]), move |t| {
            t.entries().entry(&e.id)?.put_media(&module.id, &item)?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MediaRemoveIn {
    #[serde(flatten)]
    pub target: In,
    pub item: String,
}
op! {
    MediaRemove="module.remove_media",Write,Book,"Remove a file item from an entry's media module.",fn(cx,input:MediaRemoveIn)->Done {
        let s = cx.book_v3(&input.target.book)?;
        let (e, module) = selected(cx, &s.reader_v3.view(), &input.target)?;
        if module.kind != m::ModuleKind::Media {
            return Err(WsError::invalid("module is not media"));
        }
        let item: MediaItemId = pid("item", &input.item)?;
        let id = e.id.clone();
        let replaced = media_item(&id, &module.id, item.as_str());
        let (_, at) = cx.write_book_v3(&s, Replaces::records([replaced]), move |t| {
            t.entries().entry(&e.id)?.remove_media(&module.id, &item)?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct MediaArrangeIn {
    #[serde(flatten)]
    pub target: In,
    /// `featured` (one large picture, a row of small ones to switch),
    /// `grid` or `list`; `null` goes back to the template's.
    #[serde(default)]
    pub arrangement: Option<String>,
}
op! {
    MediaArrange="module.set_arrangement",Write,Book,"Choose how this entry lays out the files of its media module (`featured`, `grid` or `list`), or go back to its template's (`null`); the template is not changed.",fn(cx,input:MediaArrangeIn)->Done {
        let s = cx.book_v3(&input.target.book)?;
        let (e, module) = selected(cx, &s.reader_v3.view(), &input.target)?;
        if module.kind != m::ModuleKind::Media {
            return Err(WsError::invalid("module is not media"));
        }
        let arrangement = input.arrangement.as_deref().map(m::MediaArrangement::parse);
        if arrangement.as_ref().is_some_and(|a| !a.is_known()) {
            return Err(WsError::invalid("unknown media arrangement"));
        }
        if e.arrangements.get(&module.id) == arrangement.as_ref() {
            cx.undo_nothing();
            return Ok(Done { id: e.id.to_string() });
        }
        let id = e.id.clone();
        let field = format!("arrangement:{}", module.id);
        let replaced = rec(CollectionV3::Entries, &id).at([field.as_str()]);
        let (_, at) = cx.write_book_v3(&s, Replaces::records([replaced]), move |t| {
            t.entries().entry(&e.id)?.arrangement(&module.id, arrangement.as_ref())?;
            Ok(())
        })?;
        undo(cx, &s, &at, vec![key("entries", &id)]);
        cx.effect(EffectAction::Updated, "entry", id.as_str(), None);
        Ok(Done { id: id.to_string() })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ProseIn {
    pub book: String,
    /// Entry or template ID, selected by `template`.
    pub owner: String,
    pub module: String,
    #[serde(default)]
    pub template: bool,
}
pub(super) fn document(cx: &Cx<'_>, i: &ProseIn) -> Result<(Arc<BookSlot>, DocId)> {
    let s = cx.book_v3(&i.book)?;
    let v = s.reader_v3.view();
    let mid: ModuleId = pid("module", &i.module)?;
    let retained = |doc: &DocId| -> Result<bool> {
        Ok(cx
            .workspace()
            .library()
            .doc_info(&doc.to_string())?
            .is_some_and(|d| d.book_id.as_deref() == Some(s.book.as_str())))
    };
    let doc = if i.template {
        let t = template_of(&v, &i.owner)?;
        let doc = template_doc(&s.book, &t.id, &mid)?;
        if !retained(&doc)?
            && !t
                .module(&mid)
                .is_some_and(|m| m.kind == m::ModuleKind::Prose)
        {
            return Err(WsError::invalid("template module is not prose"));
        }
        doc
    } else {
        let e = live(&v, &i.owner)?;
        let templates = v.templates_map();
        let doc = body_id(&e.id, &mid);
        if !retained(&doc)?
            && !e.effective_template(&templates).is_some_and(|t| {
                t.module(&mid)
                    .is_some_and(|m| m.kind == m::ModuleKind::Prose)
            })
        {
            return Err(WsError::invalid("entry module is not prose"));
        }
        doc
    };
    valid_doc(&doc)?;
    owns(cx, &s, &doc)?;
    Ok((s, doc))
}
op! {
    ProseDocument="module.prose_document",Write,Book,"Initialize an entry's or a template's prose module and return its document ID.",fn(cx,input:ProseIn)->Done {
        let (s, doc) = document(cx, &input)?;
        if let DocId::Body(body)=&doc {
            let v=s.reader_v3.view();let e=live(&v,body.entry().as_str())?;
            initialize_selected(cx,&s,&e,&v.templates_map(),&BTreeMap::new(),&BTreeMap::new(),Some(body.module()))?;
        }
        cx.create_prose(&s.book, &doc)?;
        cx.undo_nothing();
        Ok(Done {
            id: doc.to_string(),
        })
    }
}
op! {
    ProseRead="module.read_prose",Read,Shared,"Read an entry's or a template's prose module with block IDs and version.",fn(cx,input:ProseIn)->super::super::prose::ProseText {
        let (_, doc) = document(cx, &input)?;
        if cx
            .workspace()
            .library()
            .doc_info(&doc.to_string())?
            .is_none()
        {
            return Ok(super::super::prose::ProseText {
                paragraphs: Vec::new(),
                total: 0,
                version: String::new(),
            });
        }
        super::super::prose::ProseRead::run(
            cx,
            super::super::prose::ProseReadIn {
                doc: doc.to_string(),
                from: 0,
                limit: Some(usize::MAX),
            },
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct SetIn {
    #[serde(flatten)]
    pub target: ProseIn,
    pub paragraphs: Vec<super::super::prose_template::TemplateParagraph>,
}
op! {
    ProseSet="module.set_prose",Write,Book,"Write paragraphs of an entry's or a template's prose module: all of them, in order, as module.read_prose reads them. Unchanged paragraphs stay; one whose words change is edited in place and keeps its id and comments. A list item has `list` (bullet, ordered or task) and `list_level`. A task item is a checklist item and also a comment whose words are the line's: `checked` ticked resolves it, cleared reopens it, and taking the line out deletes the comment.",fn(cx,input:SetIn)->Done {
        let (s, doc) = document(cx, &input.target)?;
        super::super::prose_template::validate(&input.paragraphs)?;
        cx.create_prose(&s.book, &doc)?;
        let prose = cx.prose(&doc)?;
        let links=written_links(cx,&s,&doc);
        let at = cx.write_prose_raw(&prose, move |state| {
            let at = state.oplog_frontiers();
            let b = dr_doc::prose::BorrowedProse::new(state, &doc)?;
            let mut txn=b.txn();
            super::super::prose_template::replace_paragraphs(&mut txn, &input.paragraphs)?;
            if let Some(links)=links {let len=txn.view().len();crate::autolink::link_written_v3(&mut txn,&links,0..len)?;}
            Ok(at)
        })?;
        cx.undo_with(Invocation::new(
            "prose.restore",
            super::super::prose::ProseRestoreIn {
                doc: prose.doc.to_string(),
                at: frontiers_hex(&at),
            },
        ));
        cx.effect(EffectAction::Updated, "prose", prose.doc.to_string(), None);
        Ok(Done {
            id: prose.doc.to_string(),
        })
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReplaceIn {
    #[serde(flatten)]
    pub target: ProseIn,
    pub block_id: String,
    pub find: String,
    pub replace: String,
}
op! {
    ProseReplace="module.replace_prose",Write,Book,"Replace an exact passage in an entry's prose module, addressed by block ID.",fn(cx,input:ReplaceIn)->super::super::prose::Replaced {
        let (_, doc) = document(cx, &input.target)?;
        super::super::prose::ProseReplace::run(
            cx,
            super::super::prose::ProseReplaceIn {
                doc: doc.to_string(),
                find: input.find,
                replace: input.replace,
                block_id: Some(input.block_id),
            },
        )
    }
}
fn written_links(
    cx: &Cx<'_>,
    slot: &BookSlot,
    doc: &DocId,
) -> Option<Arc<dr_text::autolink::LinkMatcher<dr_text::autolink::LinkTarget>>> {
    (matches!(doc, DocId::Body(_))
        && cx.workspace().auto_links()
        && crate::autolink::links_for(cx.actor()))
    .then(|| crate::autolink::book_matcher(slot, doc))
}

pub(super) fn initialize(
    cx: &Cx<'_>,
    slot: &BookSlot,
    e: &m::Entry,
    templates: &BTreeMap<EntryTemplateId, m::EntryTemplate>,
    bodies: &BTreeMap<String, String>,
    looks: &BTreeMap<String, Vec<ParagraphLook>>,
) -> Result<()> {
    initialize_selected(cx, slot, e, templates, bodies, looks, None)
}

/// Gives the first paragraphs of `t` their looks, one each.
fn dress(t: &mut dr_doc::prose::ProseTxn<'_>, looks: &[ParagraphLook]) -> dr_doc::Result<()> {
    if looks.is_empty() {
        return Ok(());
    }
    let paragraphs: Vec<_> = t.view().paragraphs().map(|p| p.range).collect();
    for (look, range) in looks.iter().zip(&paragraphs) {
        if !look.attrs.is_plain() {
            t.set_block_attrs(range.start, &look.attrs)?;
        }
        for (within, style) in &look.styles {
            let at = range.start + within.start..range.start + within.end;
            if at.end <= range.end {
                t.set_style(at, style)?;
            }
        }
    }
    Ok(())
}

fn initialize_selected(
    cx: &Cx<'_>,
    slot: &BookSlot,
    e: &m::Entry,
    templates: &BTreeMap<EntryTemplateId, m::EntryTemplate>,
    bodies: &BTreeMap<String, String>,
    looks: &BTreeMap<String, Vec<ParagraphLook>>,
    only: Option<&ModuleId>,
) -> Result<()> {
    let t = e.effective_template(templates);
    let mids: Vec<ModuleId> = t
        .into_iter()
        .flat_map(|t| t.prose_modules().map(|m| m.id.clone()))
        .collect();
    for mid in bodies.keys() {
        if !mids.iter().any(|m| m.as_str() == mid) {
            return Err(WsError::invalid("initial body names a non-prose module"));
        }
    }
    if bodies.values().any(|s| s.contains('\u{fffc}')) {
        return Err(WsError::invalid(
            "initial body cannot contain an embedded-object marker",
        ));
    }
    // Prepare every source before any write; no template is read half way through an edit.
    let mut plans = Vec::new();
    for mid in mids
        .into_iter()
        .filter(|mid| only.is_none_or(|id| id == mid))
    {
        let doc = body_id(&e.id, &mid);
        valid_doc(&doc)?;
        if cx
            .workspace()
            .library()
            .doc_info(&doc.to_string())?
            .is_some()
        {
            continue;
        }
        let source = if !bodies.contains_key(mid.as_str()) {
            if let Some(t) = t {
                let id = template_doc(&slot.book, &t.id, &mid)?;
                if cx
                    .workspace()
                    .library()
                    .doc_info(&id.to_string())?
                    .is_some()
                {
                    let p = cx.prose(&id)?;
                    Some((id, p.handle.read(|d| d.fork())?))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        let looks = looks.get(mid.as_str()).cloned().unwrap_or_default();
        plans.push((doc, bodies.get(mid.as_str()).cloned(), looks, source));
    }
    for (doc, text, looks, source) in plans {
        cx.create_prose(&slot.book, &doc)?;
        let p = cx.prose(&doc)?;
        if text.is_some() || source.is_some() {
            let links = written_links(cx, slot, &doc);
            cx.write_prose(&p, move |t| {
                if let Some(text) = text {
                    if !text.is_empty() {
                        t.insert_paragraphs(0, &text)?;
                    }
                    dress(t, &looks)?;
                } else if let Some((id, copy)) = source {
                    let r = dr_doc::prose::ProseReader::from_loro(id, &copy)?;
                    t.insert_copy_v3(0, &r.view())?;
                }
                if let Some(links) = links {
                    let len = t.view().len();
                    crate::autolink::link_written_v3(t, &links, 0..len)?;
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}
