//! Typed fields shared by leaf and level modules. Drafts survive refreshes.
use dr_i18n::keys;
use dr_model::id::AssetFolderId;
use dr_shell::{
    book::Book,
    hint,
    pages::UsageFlash,
    strings::tf,
    t,
    v3::{ModuleHost, Rendered},
};
use dr_ui::{
    Theme,
    components::{
        AddMark, Button, Choices, Leaf, LeafDay, Menu, MenuItem, Mount, Seal, Ticks, Traced,
        overlay, scroll_y, select,
    },
    fonts::Role,
    glass::{self, Kind, Mode, Spec, Tone},
    input::{FieldEvent, TextArea, TextField},
    sand::{self, Icon, SandFrame},
    style::DrStyled,
    tokens::{radius, surface},
};
use dr_view_page::settlement::{self, Drafts, Drain};
use dr_workspace::{
    Actor,
    commands::{
        EntityIn,
        asset::{AssetFolderRestore, AssetRestore},
        v3::{
            module::In,
            types::{FieldDef, FieldValue},
        },
    },
    events::WsEvent,
};
use gpui::{prelude::*, *};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
};

pub fn register(cx: &mut App) {
    dr_shell::v3::add_module_view(cx, "fields", |host, window, cx| {
        let view = cx.new(|cx| TypedFields::new(host, window, cx));
        let weak = view.downgrade();
        Rendered::new(view).on_refresh(move |book, cx| {
            weak.update(cx, |v, cx| v.refresh(book, cx)).ok();
        })
    });
    dr_shell::v3::add_module_view(cx, "kv", |host, _, cx| {
        let view = cx.new(|cx| super::Fields::for_module(host, cx));
        let weak = view.downgrade();
        let add = view.downgrade();
        Rendered::new(view)
            .on_refresh(move |book, cx| {
                weak.update(cx, |v, cx| v.refresh_module(book, cx)).ok();
            })
            .with_head_action(move |window, cx| super::Fields::add_action(add.clone(), window, cx))
    });
}

/// Typed input conversion, shared with acceptance tests. Empty clears a field;
/// aliases are one per line, keeping punctuation inside a name intact.
pub fn parse(def: &FieldDef, text: &str) -> Option<FieldValue> {
    if text.is_empty() {
        return Some(FieldValue::Null);
    }
    Some(match def.field_type.as_str() {
        "number" => FieldValue::Number(text.trim().parse::<f64>().ok().filter(|n| n.is_finite())?),
        "date" => {
            dr_model::Day::parse(text)?;
            FieldValue::Text(text.into())
        }
        "aliases" => FieldValue::List(
            text.lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect(),
        ),
        "text" | "long_text" => FieldValue::Text(text.into()),
        _ => return None,
    })
}
fn text(value: &FieldValue) -> String {
    match value {
        FieldValue::Text(s) => s.clone(),
        FieldValue::Number(n) => n.to_string(),
        FieldValue::List(xs) => xs.join("\n"),
        FieldValue::Bool(b) => b.to_string(),
        FieldValue::Null => String::new(),
    }
}

/// Localized display label for built-in template enum options (`draft`,
/// `finished`, `discarded`, `drifting`, `resting`). Author-defined option
/// values pass through verbatim, and stored [`FieldValue`] strings never change.
pub fn option_label(raw: &str, cx: &App) -> SharedString {
    use dr_i18n::keys::editor_top_bar::status as s;
    match raw {
        "draft" => t(cx, s::DRAFT),
        "finished" => t(cx, s::FINISHED),
        "discarded" => t(cx, s::DISCARDED),
        "drifting" => t(cx, s::DRIFTING),
        "resting" => t(cx, s::RESTING),
        _ => raw.to_owned().into(),
    }
}
struct Input {
    area: Entity<TextArea>,
    dirty: bool,
    draft: String,
    base: FieldValue,
    _event: Subscription,
}

/// The picking menu open under a field (an entity reference's entries,
/// an image field's pictures).
#[derive(Clone, Debug)]
struct FieldMenu {
    field: String,
    at: Point<Pixels>,
    /// The row the arrows are on, 「未设置」 the first.
    row: Option<usize>,
    /// The menu's own, while it is open, and what had it.
    keyboard: FocusHandle,
    back: Option<FocusHandle>,
    scroll: ScrollHandle,
}

#[derive(Clone, Debug)]
struct TrashedImageMeta {
    name: String,
    trashed_folders: Vec<String>,
    self_trashed: bool,
}

pub struct TypedFields {
    host: ModuleHost,
    inputs: BTreeMap<String, Input>,
    alias_inputs: BTreeMap<String, (Entity<TextField>, Subscription)>,
    desired: BTreeMap<String, FieldValue>,
    writing: BTreeSet<String>,
    bases: BTreeMap<String, FieldValue>,
    stale_revisions: BTreeSet<String>,
    errors: BTreeMap<String, dr_i18n::Key>,
    error_messages: BTreeMap<String, SharedString>,
    images: Vec<(String, String)>,
    raw_images: BTreeMap<String, TrashedImageMeta>,
    images_loaded: bool,
    images_reading: bool,
    images_stale: bool,
    /// The files of the pictures the image fields show, by asset id.
    pictures: BTreeMap<String, PathBuf>,
    thumbnails: BTreeMap<String, PathBuf>,
    /// The date field typed into instead of shown as a leaf.
    editing_date: Option<String>,
    /// The aliases field whose 「添加」 field is open.
    alias_adding: Option<String>,
    menu: Option<FieldMenu>,
    _bus: Option<dr_workspace::events::Subscription>,
    _bus_task: Option<Task<()>>,
    _review_focus: Subscription,
}
impl TypedFields {
    pub fn new(host: ModuleHost, window: &mut Window, cx: &mut Context<Self>) -> Self {
        settlement::register(&host.page.library, window.window_handle(), cx);
        let (tx, mut rx) = futures::channel::mpsc::unbounded::<()>();
        let watched_book = host.page.book_id.clone();
        let bus = host.page.library.subscribe(move |ev| {
            if let WsEvent::Book(b) = ev
                && b.book.as_str() == watched_book
            {
                let _ = tx.unbounded_send(());
            }
        });
        let bus_task = cx.spawn(async move |this, cx| {
            use futures::StreamExt as _;
            while rx.next().await.is_some() {
                while rx.try_recv().is_ok() {}
                if this.update(cx, |v, cx| v.reload_images(cx)).is_err() {
                    break;
                }
            }
        });

        let review_focus = cx.observe_global::<dr_shell::ReviewFocus>(|_, cx| cx.notify());
        let mut this = Self {
            host,
            inputs: BTreeMap::new(),
            alias_inputs: BTreeMap::new(),
            desired: BTreeMap::new(),
            writing: BTreeSet::new(),
            bases: BTreeMap::new(),
            stale_revisions: BTreeSet::new(),
            errors: BTreeMap::new(),
            error_messages: BTreeMap::new(),
            images: Vec::new(),
            raw_images: BTreeMap::new(),
            images_loaded: false,
            images_reading: false,
            images_stale: false,
            pictures: BTreeMap::new(),
            thumbnails: BTreeMap::new(),
            editing_date: None,
            alias_adding: None,
            menu: None,
            _bus: Some(bus),
            _bus_task: Some(bus_task),
            _review_focus: review_focus,
        };
        this.sync(window, cx);
        this.reload_images(cx);
        this
    }
    fn reload_images(&mut self, cx: &mut Context<Self>) {
        if !settlement::accepts(cx) {
            return;
        }
        if self.images_reading {
            self.images_stale = true;
            return;
        }
        self.images_reading = true;
        let (lib, book) = (
            self.host.page.library.clone(),
            self.host.page.book_id.clone(),
        );
        let wanted: Vec<String> = self
            .host
            .module
            .config
            .defs
            .iter()
            .filter(|d| d.field_type == "image")
            .map(|d| text(&self.current_field_value(&d.id)))
            .filter(|id| !id.is_empty())
            .collect();
        let files = lib.clone();
        let read = cx.background_spawn(async move {
            let pictures: BTreeMap<String, PathBuf> = wanted
                .into_iter()
                .filter_map(|id| {
                    let path = dr_view_page::custom::picture_path(&files, &id)?;
                    Some((id, path))
                })
                .collect();
            dr_editor::v3::read(&lib, &book, |v| {
                let mut live = v.assets();
                live.sort_by(|a, b| {
                    dr_model::pos::cmp_pos((a.pos.as_ref(), &a.id), (b.pos.as_ref(), &b.id))
                });
                let live_ids: HashSet<String> = live.iter().map(|a| a.id.to_string()).collect();
                let images = live
                    .into_iter()
                    .filter(|a| a.kind == dr_model::kind::AssetKind::Image)
                    .map(|a| (a.id.to_string(), a.name))
                    .collect::<Vec<_>>();
                let raw_folders: HashMap<AssetFolderId, dr_model::shared::AssetFolder> = v
                    .asset_folders_raw()
                    .into_iter()
                    .map(|f| (f.id.clone(), f))
                    .collect();
                let mut raw_images = BTreeMap::new();
                for a in v.assets_raw() {
                    if a.kind != dr_model::kind::AssetKind::Image
                        || live_ids.contains(a.id.as_str())
                    {
                        continue;
                    }
                    let mut trashed_folders = Vec::new();
                    let mut cur = a.folder.clone();
                    let mut visited = HashSet::new();
                    while let Some(fid) = cur {
                        if !visited.insert(fid.clone()) {
                            break;
                        }
                        if let Some(f) = raw_folders.get(&fid) {
                            if f.is_trashed() {
                                trashed_folders.push(f.id.to_string());
                            }
                            cur = f.parent.clone();
                        } else {
                            break;
                        }
                    }
                    trashed_folders.reverse();
                    raw_images.insert(
                        a.id.to_string(),
                        TrashedImageMeta {
                            name: a.name.clone(),
                            trashed_folders,
                            self_trashed: a.is_trashed(),
                        },
                    );
                }
                (images, raw_images)
            })
            .map(|(images, raw_images)| {
                let thumbnails: BTreeMap<String, PathBuf> = images
                    .iter()
                    .filter_map(|(id, _)| {
                        let path = dr_view_page::custom::thumbnail_path(&files, id)?;
                        Some((id.clone(), path))
                    })
                    .collect();
                (images, raw_images, pictures, thumbnails)
            })
        });
        cx.spawn(async move |this, cx| {
            let result = read.await;
            this.update(cx, |v, cx| {
                v.images_reading = false;
                if let Ok((images, raw_images, pictures, thumbnails)) = result {
                    v.images = images;
                    v.raw_images = raw_images;
                    v.pictures = pictures;
                    v.thumbnails = thumbnails;
                    v.images_loaded = true;
                }
                if std::mem::take(&mut v.images_stale) {
                    v.reload_images(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn current_field_value(&self, id: &str) -> FieldValue {
        self.desired
            .get(id)
            .cloned()
            .unwrap_or_else(|| self.stored(id))
    }

    pub fn image_is_gone(&self, id: &str) -> bool {
        if !self.images_loaded {
            return false;
        }
        let retained = text(&self.current_field_value(id));
        !retained.is_empty() && !self.images.iter().any(|(aid, _)| aid == &retained)
    }

    pub fn image_can_restore(&self, id: &str) -> bool {
        if !self.image_is_gone(id) {
            return false;
        }
        let retained = text(&self.current_field_value(id));
        self.raw_images.contains_key(&retained)
    }

    pub fn restore_image_field(&mut self, id: &str, cx: &mut Context<Self>) {
        if !settlement::accepts(cx) {
            return;
        }
        let retained = text(&self.current_field_value(id));
        let Some(meta) = self.raw_images.get(&retained).cloned() else {
            return;
        };
        let lib = self.host.page.library.clone();
        let book = self.host.page.book_id.clone();
        let job = cx.background_spawn(async move {
            for fid in meta.trashed_folders {
                lib.run::<AssetFolderRestore>(
                    &Actor::User,
                    EntityIn {
                        book: book.clone(),
                        id: fid,
                    },
                )?;
            }
            if meta.self_trashed {
                lib.run::<AssetRestore>(
                    &Actor::User,
                    EntityIn {
                        book: book.clone(),
                        id: retained,
                    },
                )?;
            }
            Book::load(&lib, &book)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |v, cx| {
                if let Ok(book) = result {
                    v.host.page.book = Rc::new(book);
                }
                v.reload_images(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn clear_image_field(&mut self, id: &str, cx: &mut Context<Self>) {
        let base = self.current_field_value(id);
        self.set_from(id, FieldValue::Null, base, false, cx);
    }
    pub fn refresh(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        if let Some(incoming) = book.v3() {
            if self.stale_revisions.contains(&incoming.revision)
                && self
                    .host
                    .page
                    .book
                    .v3()
                    .is_some_and(|b| b.revision != incoming.revision)
            {
                return;
            }
            if !self.writing.is_empty() {
                self.stale_revisions.insert(incoming.revision.clone());
            }
        }
        if let Some(module) = book
            .v3()
            .and_then(|b| b.template_of(&self.host.entry))
            .and_then(|t| t.modules.iter().find(|m| m.id == self.host.module.id))
        {
            self.host.module = module.clone();
        }
        self.host.page.book = book;
        self.reload_images(cx);
        cx.notify();
    }
    pub fn input(&self, id: &str) -> Option<Entity<TextArea>> {
        self.inputs.get(id).map(|i| i.area.clone())
    }
    pub fn is_settled(&self) -> bool {
        self.writing.is_empty()
            && self.desired.is_empty()
            && self.errors.is_empty()
            && self.inputs.values().all(|i| !i.dirty)
    }
    fn stored(&self, id: &str) -> FieldValue {
        self.host
            .page
            .book
            .v3()
            .and_then(|b| b.entry(&self.host.entry))
            .and_then(|e| e.fields.get(&self.host.module.id))
            .and_then(|f| f.get(id))
            .cloned()
            .unwrap_or(FieldValue::Null)
    }
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for def in self.host.module.config.defs.clone() {
            if def.field_type == "aliases" {
                if !self.alias_inputs.contains_key(&def.id) {
                    let ph = hint(keys::v3_shell::ALIASES_ADD);
                    let field = cx.new(|cx| {
                        TextField::new(
                            SharedString::from(format!(
                                "v3-alias-input-{}-{}",
                                self.host.module.id, def.id
                            )),
                            window,
                            cx,
                        )
                        .small()
                        .placeholder(ph)
                    });
                    let fid = def.id.clone();
                    let sub =
                        cx.subscribe_in(
                            &field,
                            window,
                            move |v, field, event, _, cx| match event {
                                FieldEvent::Submitted(_) => v.take_alias(&fid, cx),
                                FieldEvent::Cancelled => {
                                    field.update(cx, |f, cx| f.set_text("", cx));
                                    v.alias_adding = None;
                                    cx.notify();
                                }
                                FieldEvent::Blurred => {
                                    v.take_alias(&fid, cx);
                                    if field.read(cx).text().trim().is_empty() {
                                        v.alias_adding = None;
                                        cx.notify();
                                    }
                                }
                                FieldEvent::Changed(_) => {}
                            },
                        );
                    self.alias_inputs.insert(def.id, (field, sub));
                }
                continue;
            }
            if !matches!(
                def.field_type.as_str(),
                "text" | "long_text" | "number" | "date"
            ) {
                continue;
            }
            let base = self.stored(&def.id);
            let value = text(&base);
            if let Some(input) = self.inputs.get_mut(&def.id) {
                if !input.dirty
                    && !self.desired.contains_key(&def.id)
                    && !self.writing.contains(&def.id)
                    && !input.area.focus_handle(cx).is_focused(window)
                    && input.area.read(cx).text() != value
                {
                    input.draft = value.clone();
                    input.base = base;
                    input.area.update(cx, |a, cx| a.set_text(value, cx));
                }
            } else {
                let area = cx.new(|cx| {
                    TextArea::new(
                        SharedString::from(format!("v3-field-{}-{}", self.host.module.id, def.id)),
                        window,
                        cx,
                    )
                    .with_text(value.clone())
                });
                let id = def.id.clone();
                let event =
                    cx.subscribe_in(&area, window, move |v, area, event, _, cx| match event {
                        FieldEvent::Changed(value) => {
                            if let Some(input) = v.inputs.get_mut(&id) {
                                if settlement::accepts(cx) {
                                    input.draft = value.clone();
                                    input.dirty = true;
                                    settlement::typed(cx);
                                } else {
                                    area.update(cx, |a, cx| a.set_text(input.draft.clone(), cx));
                                }
                            }
                        }
                        FieldEvent::Blurred | FieldEvent::Submitted(_) => {
                            v.flush(&id, cx);
                            if v.editing_date.as_deref() == Some(id.as_str()) {
                                v.editing_date = None;
                                cx.notify();
                            }
                        }
                        FieldEvent::Cancelled => {
                            if v.writing.contains(&id)
                                || v.desired.contains_key(&id)
                                || v.errors.get(&id) == Some(&dr_i18n::keys::k4_pages::SAVE_FAILED)
                            {
                                return;
                            }
                            if !settlement::accepts(cx) {
                                return;
                            }
                            let base = v.stored(&id);
                            let value = text(&base);
                            area.update(cx, |a, cx| a.set_text(value.clone(), cx));
                            if let Some(input) = v.inputs.get_mut(&id) {
                                input.dirty = false;
                                input.draft = value;
                                input.base = base;
                            }
                            v.errors.remove(&id);
                            cx.notify();
                        }
                    });
                self.inputs.insert(
                    def.id,
                    Input {
                        area,
                        dirty: false,
                        draft: value,
                        base,
                        _event: event,
                    },
                );
            }
        }
    }
    fn flush(&mut self, id: &str, cx: &mut Context<Self>) {
        if !settlement::accepts(cx)
            || self.errors.get(id) == Some(&dr_i18n::keys::k4_pages::SAVE_FAILED)
        {
            return;
        }
        let Some(input) = self.inputs.get(id).filter(|i| i.dirty) else {
            return;
        };
        let Some(def) = self.host.module.config.defs.iter().find(|d| d.id == id) else {
            return;
        };
        if let Some(value) = parse(def, &input.draft) {
            self.set_from(id, value, input.base.clone(), false, cx);
        } else {
            self.errors
                .insert(id.into(), dr_i18n::keys::k4_pages::INVALID_VALUE);
            cx.notify();
        }
    }
    pub fn set(&mut self, id: &str, value: FieldValue, cx: &mut Context<Self>) {
        let base = self
            .inputs
            .get(id)
            .map(|i| i.base.clone())
            .unwrap_or_else(|| self.stored(id));
        self.set_from(id, value, base, false, cx);
    }
    fn set_from(
        &mut self,
        id: &str,
        value: FieldValue,
        base: FieldValue,
        retry: bool,
        cx: &mut Context<Self>,
    ) {
        if !settlement::accepts(cx) {
            return;
        }
        self.bases.entry(id.into()).or_insert(base.clone());
        self.desired.insert(id.into(), value.clone());
        if self.errors.get(id) == Some(&dr_i18n::keys::k4_pages::SAVE_FAILED) && !retry {
            cx.notify();
            return;
        }
        self.errors.remove(id);
        self.error_messages.remove(id);
        if value == base && !self.writing.contains(id) && !retry {
            self.desired.remove(id);
            self.bases.remove(id);
            if let Some(input) = self.inputs.get_mut(id) {
                input.dirty = false;
            }
        } else {
            self.pump(id, retry, cx);
        }
        cx.notify();
    }
    /// Adds what is typed in the field for one more name, and empties it.
    /// While the app is closing its views the words stay there for
    /// [`Drafts::drain`].
    fn take_alias(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(input) = self.alias_inputs.get(id).map(|(input, _)| input.clone()) else {
            return;
        };
        let typed = input.read(cx).text().trim().to_owned();
        if !typed.is_empty() && settlement::accepts(cx) {
            self.add_aliases(id, &typed, cx);
            input.update(cx, |f, cx| f.set_text("", cx));
        }
    }

    fn add_aliases(&mut self, id: &str, raw: &str, cx: &mut Context<Self>) {
        let base = self.current_field_value(id);
        let mut xs = match &base {
            FieldValue::List(list) => list.clone(),
            FieldValue::Text(s) if !s.trim().is_empty() => vec![s.trim().to_owned()],
            _ => Vec::new(),
        };
        let mut changed = false;
        for part in raw.split(['\n', ',', '，', '、']) {
            let trimmed = part.trim();
            if !trimmed.is_empty() && !xs.iter().any(|x| x == trimmed) {
                xs.push(trimmed.to_owned());
                changed = true;
            }
        }
        if changed {
            let next = if xs.is_empty() {
                FieldValue::Null
            } else {
                FieldValue::List(xs)
            };
            self.set_from(id, next, base, false, cx);
        }
    }

    fn remove_alias(&mut self, id: &str, alias: &str, cx: &mut Context<Self>) {
        let base = self.current_field_value(id);
        let mut xs = match &base {
            FieldValue::List(list) => list.clone(),
            FieldValue::Text(s) if !s.trim().is_empty() => vec![s.trim().to_owned()],
            _ => Vec::new(),
        };
        let before = xs.len();
        xs.retain(|x| x != alias);
        if xs.len() != before {
            let next = if xs.is_empty() {
                FieldValue::Null
            } else {
                FieldValue::List(xs)
            };
            self.set_from(id, next, base, false, cx);
        }
    }

    fn retry(&mut self, id: &str, cx: &mut Context<Self>) {
        if !settlement::accepts(cx) {
            return;
        }
        if let Some(input) = self.inputs.get(id) {
            let Some(value) = self
                .host
                .module
                .config
                .defs
                .iter()
                .find(|d| d.id == id)
                .and_then(|d| parse(d, &input.draft))
            else {
                return;
            };
            self.desired.insert(id.into(), value);
        }
        self.errors.remove(id);
        self.pump(id, true, cx);
    }
    fn pump(&mut self, id: &str, retry: bool, cx: &mut Context<Self>) {
        if self.writing.contains(id) {
            return;
        }
        let Some(value) = self.desired.get(id).cloned() else {
            return;
        };
        let base = self
            .bases
            .get(id)
            .cloned()
            .unwrap_or_else(|| self.stored(id));
        if let Some(book) = self.host.page.book.v3() {
            self.stale_revisions.insert(book.revision.clone());
        }
        self.writing.insert(id.into());
        let (field, sent) = (id.to_owned(), value.clone());
        let target = In {
            book: self.host.page.book_id.clone(),
            entry: self.host.entry.clone(),
            module: self.host.module.id.clone(),
        };
        let lib = self.host.page.library.clone();
        let worker = lib.clone();
        let field_id = field.clone();
        let clash_slot = std::sync::Arc::new(std::sync::Mutex::new(None::<(String, String)>));
        let clash_worker = clash_slot.clone();
        let (job, ticket) = settlement::write(&lib, cx, async move {
            let book = target.book.clone();
            if let Err(err) = settlement::field(&worker, target, field_id, base, value, retry) {
                if let dr_workspace::WsError::Violation(ref viol) = err
                    && let Some(ref clash) = viol.clash
                {
                    *clash_worker.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((clash.name.clone(), clash.other_title.clone()));
                }
                return Err(err);
            }
            Book::load(&worker, &book)
        });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            if this
                .update(cx, |v, cx| {
                    v.writing.remove(&field);
                    match result {
                        Ok(book) => {
                            v.host.page.book = Rc::new(book);
                            v.bases.insert(field.clone(), sent.clone());
                            if let Some(input) = v.inputs.get_mut(&field) {
                                input.base = sent.clone();
                                input.dirty = v
                                    .host
                                    .module
                                    .config
                                    .defs
                                    .iter()
                                    .find(|d| d.id == field)
                                    .and_then(|d| parse(d, &input.draft))
                                    != Some(sent.clone());
                            }
                            if v.desired.get(&field) == Some(&sent) {
                                v.desired.remove(&field);
                                v.bases.remove(&field);
                            } else {
                                v.pump(&field, false, cx);
                            }
                            if v.host
                                .module
                                .config
                                .defs
                                .iter()
                                .any(|d| d.id == field && d.field_type == "image")
                            {
                                v.reload_images(cx);
                            }
                        }
                        Err(error) => {
                            log::warn!("v3 field: {error}");
                            let clash = clash_slot.lock().unwrap_or_else(|e| e.into_inner()).take();
                            if let Some((name, other_title)) = clash {
                                let msg = tf(
                                    cx,
                                    keys::element_editor::alerts::ALIAS_CONFLICT,
                                    &[("name", &name), ("conflicting", &other_title)],
                                );
                                v.desired.remove(&field);
                                v.bases.remove(&field);
                                v.errors.remove(&field);
                                v.error_messages.insert(field, msg);
                            } else {
                                v.error_messages.remove(&field);
                                v.errors.insert(field, dr_i18n::keys::k4_pages::SAVE_FAILED);
                            }
                        }
                    }
                    cx.notify();
                })
                .is_ok()
            {
                ticket.acknowledge();
            }
        })
        .detach();
    }
    fn choices(&self, def: &FieldDef, cx: &App) -> Vec<(String, SharedString)> {
        let mut choices = vec![(String::new(), t(cx, dr_i18n::keys::k4_pages::UNSET))];
        match def.field_type.as_str() {
            "entity_ref" => choices.extend(
                self.host
                    .page
                    .book
                    .v3()
                    .into_iter()
                    .flat_map(|b| &b.entries)
                    .filter(|e| {
                        e.deleted_at.is_none()
                            && def
                                .target_template
                                .as_ref()
                                .is_none_or(|t| e.template.as_ref() == Some(t))
                    })
                    .map(|e| (e.id.clone(), e.title.clone().into())),
            ),
            "image" => choices.extend(
                self.images
                    .iter()
                    .map(|(id, title)| (id.clone(), title.clone().into())),
            ),
            _ => choices.extend(def.options.iter().map(|s| (s.clone(), option_label(s, cx)))),
        }
        choices
    }
}
/// The key column's width, and the gap between it and the value, px
/// (r1204, the entry page's 「砂笔」 field rows).
pub const KEY_WIDTH: f32 = 84.0;
pub const KEY_GAP: f32 = 14.0;
/// Between one field row and the next.
pub const ROW_GAP: f32 = 14.0;
/// A written value's line: words, a paragraph, a number.
const WORDS: (f32, f32) = (16.0, 26.0);
const PARAGRAPH: (f32, f32) = (16.0, 28.0);
const NUMBER: (f32, f32) = (28.0, 34.0);
/// How wide an empty one-line value's rule is, and how tall an empty
/// paragraph's room.
const BLANK_WIDTH: f32 = 140.0;
const BLANK_PARAGRAPH: f32 = 56.0;

/// A phone's rows (the phone prototype's `.kv`): the names' column is as wide
/// as the longest name wants between these two (a longer one wraps), and a
/// hairline stands between two rows, this far from each.
const PHONE_KEY: (f32, f32) = (58.0, 96.0);
const PHONE_ROW_PAD: f32 = 10.0;

/// How wide the names' column is on a phone, names written at `size`: a
/// full-width character is as wide as the size, any other a little over
/// half of it.
pub fn phone_key_width<'a>(names: impl Iterator<Item = &'a str>, size: f32) -> f32 {
    names
        .map(|name| {
            name.chars()
                .map(|c| {
                    if c as u32 >= 0x2e80 {
                        size
                    } else {
                        size * 0.58
                    }
                })
                .sum::<f32>()
        })
        .fold(0.0, f32::max)
        .ceil()
        .clamp(PHONE_KEY.0, PHONE_KEY.1)
}

/// `YYYY-MM-DD` as a calendar leaf, the weekday in the interface's
/// language; `None` for anything else.
pub fn leaf_day(text: &str, cx: &App) -> Option<LeafDay> {
    use chrono::Datelike as _;
    let date = chrono::NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d").ok()?;
    let names = [
        keys::entry_page::weekday::SUNDAY,
        keys::entry_page::weekday::MONDAY,
        keys::entry_page::weekday::TUESDAY,
        keys::entry_page::weekday::WEDNESDAY,
        keys::entry_page::weekday::THURSDAY,
        keys::entry_page::weekday::FRIDAY,
        keys::entry_page::weekday::SATURDAY,
    ];
    let weekday = names[date.weekday().num_days_from_sunday() as usize];
    Some(LeafDay {
        year: date.year(),
        month: date.month(),
        day: date.day(),
        weekday: t(cx, weekday),
    })
}

impl TypedFields {
    /// A typed value (words, a paragraph, a number, a date being typed): the
    /// field itself, in the value's type, with the glass ring under the
    /// pointer. Empty and not being typed into, a faint rule shows where it
    /// goes.
    fn written(
        &self,
        def: &FieldDef,
        input: &Input,
        focused: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Theme::of(window, cx).palette;
        let phone = dr_ui::touch::is_phone(cx);
        let kind = def.field_type.as_str();
        let blank = !focused && input.area.read(cx).text().is_empty();
        let ((size, line), role) = match kind {
            "number" => (NUMBER, Role::Structure),
            "long_text" => (PARAGRAPH, Role::Prose),
            _ => (WORDS, Role::Prose),
        };
        let id = SharedString::from(format!("v3-written-{}-{}", self.host.module.id, def.id));
        let selector = format!("{id}{}", if blank { "-blank" } else { "" });
        glass::glass_box(
            id,
            Kind::Hidden,
            Mode::default(),
            false,
            Spec::new(Tone::Clear, radius::SM),
            window,
            cx,
        )
        .debug_selector(move || selector)
        .px(px(4.0))
        .mx(px(-4.0))
        .font_role(role)
        .type_px(size, line)
        .text_color(p.ink(1).solid())
        // Between a phone's rows a hairline stands already: the rule is the
        // same short one for every kind, and all of the row takes the tap.
        .when(blank && phone, |el| {
            el.relative().child(
                div()
                    .absolute()
                    .left(px(4.0))
                    .bottom_0()
                    .w(px(BLANK_WIDTH))
                    .h(px(surface::HAIRLINE))
                    .bg(p.ink(6).solid()),
            )
        })
        .when(blank && !phone, |el| {
            let el = el
                .border_b(px(surface::HAIRLINE))
                .border_color(p.ink(6).solid());
            if kind == "long_text" {
                // All of its room is pressed to write in, not the first line
                // alone.
                let area = input.area.clone();
                el.min_h(px(BLANK_PARAGRAPH))
                    .cursor(CursorStyle::IBeam)
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        window.focus(&area.focus_handle(cx), cx);
                        window.prevent_default();
                    })
            } else {
                el.self_start().w(px(BLANK_WIDTH + 8.0))
            }
        })
        .child(input.area.clone())
        .into_any_element()
    }

    /// The entries an entity reference can pick, or the pictures an image
    /// field can, with 「未设置」 first: the menu a press on the value opens.
    fn render_menu(
        &self,
        menu: &FieldMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let def = self
            .host
            .module
            .config
            .defs
            .iter()
            .find(|d| d.id == menu.field)?
            .clone();
        let value = self.current_field_value(&def.id);
        let current = text(&value);
        let base = format!("v3-field-menu-{}-{}", self.host.module.id, def.id);
        let weak = cx.weak_entity();
        let before = value.clone();
        // What Enter picks, row by row.
        let mut rows: Vec<String> = Vec::new();
        let list = if def.field_type == "image" {
            rows.push(String::new());
            rows.extend(self.images.iter().map(|(id, _)| id.clone()));
            let choices: Vec<dr_view_page::custom::ImageChoice> = self
                .images
                .iter()
                .map(|(id, name)| dr_view_page::custom::ImageChoice {
                    id: id.clone(),
                    label: SharedString::from(name.clone()),
                    thumb: self.thumbnails.get(id).cloned(),
                    checked: current == *id,
                })
                .collect();
            let (weak_pick, field_pick, before_pick) = (weak.clone(), def.id.clone(), value);
            let on_pick: dr_view_page::custom::ImagePickHandler =
                Rc::new(move |choice, window, cx| {
                    let choice = choice.unwrap_or_default();
                    weak_pick
                        .update(cx, |v, cx| {
                            v.pick(&field_pick, choice, before_pick.clone(), window, cx)
                        })
                        .ok();
                });
            dr_view_page::custom::image_picker_menu(
                dr_view_page::custom::ImagePickerSpec {
                    base: base.clone(),
                    scroll_selector: "v3-field-image-menu-scroll",
                    row_selector_prefix: "v3-field-image-menu-row",
                    unset_label: t(cx, dr_i18n::keys::k4_pages::UNSET),
                    unset_checked: current.is_empty(),
                    choices,
                    lit: menu.row,
                    scroll: Some(menu.scroll.clone()),
                    on_pick,
                },
                window,
                cx,
            )
        } else {
            let items: Vec<AnyElement> = self
                .choices(&def, cx)
                .into_iter()
                .enumerate()
                .map(|(i, (choice, label))| {
                    let (weak, field, before) = (weak.clone(), def.id.clone(), value.clone());
                    let checked = choice == current;
                    rows.push(choice.clone());
                    MenuItem::plain(SharedString::from(format!("{base}-{i}")), label)
                        .checked(checked)
                        .current(menu.row == Some(i))
                        .on_click(move |_, window, cx| {
                            let choice = choice.clone();
                            weak.update(cx, |v, cx| {
                                v.pick(&field, choice, before.clone(), window, cx)
                            })
                            .ok();
                        })
                        .into_any_element()
                })
                .collect();
            Menu::new(SharedString::from(base.clone()))
                .child(
                    scroll_y(SharedString::from(format!("{base}-scroll")))
                        .max_h(px(280.0))
                        .track_scroll(&menu.scroll)
                        .children(items),
                )
                .into_any_element()
        };
        let selector = base.clone();
        let field = def.id.clone();
        Some(
            overlay::float(
                overlay::Place::Point(menu.at),
                overlay::Layer::Popover,
                div()
                    .debug_selector(move || selector.clone())
                    .track_focus(&menu.keyboard)
                    .key_context(select::KEY_CONTEXT)
                    .on_action(cx.listener(|v, _: &select::Close, window, cx| {
                        v.close_menu(window, cx);
                    }))
                    .on_key_down(cx.listener(move |v, e: &KeyDownEvent, window, cx| {
                        let Some(menu) = &mut v.menu else {
                            return;
                        };
                        let last = rows.len().saturating_sub(1);
                        match e.keystroke.key.as_str() {
                            "down" | "right" => {
                                menu.row = Some(menu.row.map_or(0, |row| (row + 1).min(last)));
                            }
                            "up" | "left" => {
                                menu.row = Some(menu.row.map_or(last, |row| row.saturating_sub(1)));
                            }
                            "enter" | "space" => {
                                if let Some(choice) = menu.row.and_then(|row| rows.get(row)) {
                                    v.pick(&field, choice.clone(), before.clone(), window, cx);
                                }
                                cx.stop_propagation();
                                return;
                            }
                            _ => return,
                        }
                        if let Some(row) = menu.row {
                            menu.scroll.scroll_to_item(row);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }))
                    .on_mouse_down_out(cx.listener(|v, _, window, cx| v.close_menu(window, cx)))
                    .child(list),
            )
            .into_any_element(),
        )
    }

    /// Opens the picking menu of `field` under the pointer, with the
    /// keyboard.
    fn open_menu(&mut self, field: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !settlement::accepts(cx) {
            return;
        }
        let keyboard = cx.focus_handle();
        let back = window.focused(cx);
        keyboard.focus(window, cx);
        self.menu = Some(FieldMenu {
            field: field.to_owned(),
            at: window.mouse_position() + point(px(0.0), px(6.0)),
            row: None,
            keyboard,
            back,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    /// Puts the picking menu away; the keyboard goes back where it was.
    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take()
            && menu.keyboard.is_focused(window)
            && let Some(back) = menu.back
        {
            back.focus(window, cx);
        }
        cx.notify();
    }

    /// `choice` out of the picking menu: an entry's or a picture's id, empty
    /// for none.
    fn pick(
        &mut self,
        field: &str,
        choice: String,
        before: FieldValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        let next = if choice.is_empty() {
            FieldValue::Null
        } else {
            FieldValue::Text(choice)
        };
        self.set_from(field, next, before, false, cx);
    }

    /// An entity reference: the entry picked, traced, or a plus while none
    /// is; a press opens the entries to pick from.
    fn entry_ref(&self, def: &FieldDef, value: &FieldValue, cx: &mut Context<Self>) -> AnyElement {
        let id = SharedString::from(format!("v3-ref-{}-{}", self.host.module.id, def.id));
        let field = def.id.clone();
        let weak = cx.weak_entity();
        let open = move |window: &mut Window, cx: &mut App| {
            weak.update(cx, |v, cx| v.open_menu(&field, window, cx))
                .ok();
        };
        let picked = text(value);
        if picked.is_empty() {
            return div()
                .min_h(px(WORDS.1))
                .flex()
                .items_center()
                .child(AddMark::new(id, def.name.clone()).on_press(open))
                .into_any_element();
        }
        let book = &self.host.page.book;
        let entry = book
            .v3()
            .and_then(|b| b.entry(&picked))
            .filter(|e| e.deleted_at.is_none());
        let traced = match entry {
            Some(e) => {
                let (mark, color) = dr_shell::v3::entry_target(&e.id)
                    .map(|t| book.mark(&t))
                    .unwrap_or((sand::Kind::Element, None));
                Traced::new(id, e.title.clone()).mark(mark, color)
            }
            // An entry since deleted: what was kept, said so.
            None => Traced::new(id, t(cx, dr_i18n::keys::k4_pages::RETAINED)),
        };
        div().flex().child(traced.on_press(open)).into_any_element()
    }

    /// An image field: the picture in its mount, or the empty mount; a
    /// press opens the book's pictures to pick from.
    fn image(&self, def: &FieldDef, value: &FieldValue, cx: &mut Context<Self>) -> AnyElement {
        let id = SharedString::from(format!("v3-mount-{}-{}", self.host.module.id, def.id));
        let field = def.id.clone();
        let weak = cx.weak_entity();
        let picked = text(value);
        let mut mount = Mount::new(id)
            .name(def.name.clone())
            .on_press(move |window, cx| {
                weak.update(cx, |v, cx| v.open_menu(&field, window, cx))
                    .ok();
            });
        if let Some(path) = self
            .pictures
            .get(&picked)
            .or_else(|| self.thumbnails.get(&picked))
        {
            mount = mount.picture(img(path.clone()).size_full().object_fit(ObjectFit::Contain));
        }
        div().flex().child(mount).into_any_element()
    }

    /// The aliases: the names joined by 「、」, each with a × under the
    /// pointer; a plus opens the field that adds more.
    fn aliases(
        &self,
        def: &FieldDef,
        value: &FieldValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let id = def.id.clone();
        let aliases: Vec<String> = match value {
            FieldValue::List(xs) => xs.clone(),
            FieldValue::Text(s) if !s.trim().is_empty() => vec![s.trim().to_owned()],
            _ => Vec::new(),
        };
        let weak = cx.weak_entity();
        let mut names = div()
            .min_h(px(WORDS.1))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_x(px(4.0))
            .font_role(Role::Prose)
            .type_px(WORDS.0, WORDS.1)
            .text_color(p.ink(1).solid());
        let count = aliases.len();
        for (ix, alias) in aliases.into_iter().enumerate() {
            let group = SharedString::from(format!("v3-alias-{}-{}-{ix}", self.host.module.id, id));
            let (remove_id, remove_alias, weak_rm) = (id.clone(), alias.clone(), weak.clone());
            let rm_label = t(cx, keys::v3_shell::ALIASES_REMOVE);
            names = names.child(
                div()
                    .id(SharedString::from(format!(
                        "v3-alias-pill-{}-{}-{ix}",
                        self.host.module.id, id
                    )))
                    .group(group.clone())
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(alias)
                    .child(
                        div()
                            .id(SharedString::from(format!(
                                "v3-alias-rm-{}-{}-{ix}",
                                self.host.module.id, id
                            )))
                            .role(gpui::Role::Button)
                            .aria_label(rm_label)
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(radius::XS))
                            .map(|el| {
                                if theme.touch() {
                                    el.p(px(8.0)).mx(px(-4.0))
                                } else {
                                    el.p(px(2.0))
                                        .invisible()
                                        .group_hover(group, |st| st.visible())
                                        .hover(|st| st.bg(p.wash_hover()))
                                }
                            })
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = weak_rm.update(cx, |v, cx| {
                                    v.remove_alias(&remove_id, &remove_alias, cx);
                                });
                            })
                            .child(sand::icon(Icon::Close, 10.0, p.ink(4).solid())),
                    ),
            );
            if ix + 1 < count {
                names = names.child(div().text_color(p.ink(4).solid()).child("、"));
            }
        }
        let adding = self.alias_adding.as_deref() == Some(id.as_str());
        match self.alias_inputs.get(&id) {
            Some((input, _)) if adding || !input.read(cx).text().is_empty() => {
                names = names.child(div().min_w(px(120.0)).max_w(px(200.0)).child(input.clone()));
            }
            Some((input, _)) => {
                let handle = input.focus_handle(cx);
                let (weak, field) = (weak.clone(), id.clone());
                names = names.child(
                    AddMark::new(
                        SharedString::from(format!("v3-alias-add-{}-{}", self.host.module.id, id)),
                        t(cx, keys::v3_shell::ALIASES_ADD),
                    )
                    .on_press(move |window, cx| {
                        weak.update(cx, |v, cx| {
                            v.alias_adding = Some(field.clone());
                            cx.notify();
                        })
                        .ok();
                        window.focus(&handle, cx);
                    }),
                );
            }
            None => {}
        }
        names.into_any_element()
    }
}

impl Render for TypedFields {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync(window, cx);
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let phone = theme.touch();
        let defs = self.host.module.config.defs.clone();
        let key_width = if phone {
            phone_key_width(defs.iter().map(|d| d.name.as_str()), s.label)
        } else {
            KEY_WIDTH
        };
        let rows = defs.len();
        let mut list = div()
            .flex()
            .flex_col()
            .when(!phone, |el| el.gap(px(ROW_GAP)));
        for (nth, def) in defs.into_iter().enumerate() {
            let value = self
                .desired
                .get(&def.id)
                .cloned()
                .unwrap_or_else(|| self.stored(&def.id));
            let weak = cx.weak_entity();
            let id = def.id.clone();
            let focused = self
                .inputs
                .get(&id)
                .is_some_and(|i| i.area.focus_handle(cx).is_focused(window));
            let field = match def.field_type.as_str() {
                "aliases" => self.aliases(&def, &value, window, cx),
                "date" if self.inputs.contains_key(&id) => {
                    let input = &self.inputs[&id];
                    let typing = focused
                        || input.dirty
                        || self.editing_date.as_deref() == Some(id.as_str())
                        || self.errors.contains_key(&id);
                    match leaf_day(&text(&value), cx) {
                        Some(day) if !typing => {
                            let handle = input.area.focus_handle(cx);
                            let (weak, field) = (weak.clone(), id.clone());
                            div()
                                .flex()
                                .child(
                                    Leaf::new(
                                        SharedString::from(format!(
                                            "v3-leaf-{}-{}",
                                            self.host.module.id, id
                                        )),
                                        Some(day),
                                    )
                                    .name(def.name.clone())
                                    .on_press(
                                        move |window, cx| {
                                            weak.update(cx, |v, cx| {
                                                v.editing_date = Some(field.clone());
                                                cx.notify();
                                            })
                                            .ok();
                                            window.focus(&handle, cx);
                                        },
                                    ),
                                )
                                .into_any_element()
                        }
                        _ => self.written(&def, input, focused, window, cx),
                    }
                }
                "text" | "long_text" | "number" | "date" if self.inputs.contains_key(&id) => {
                    self.written(&def, &self.inputs[&id], focused, window, cx)
                }
                "toggle" => {
                    let on = matches!(value, FieldValue::Bool(true));
                    let (weak, old) = (weak.clone(), value.clone());
                    div()
                        .h(px(WORDS.1))
                        .flex()
                        .items_center()
                        .child(
                            Seal::new(
                                SharedString::from(format!(
                                    "v3-seal-{}-{}",
                                    self.host.module.id, id
                                )),
                                on,
                                def.name.clone(),
                            )
                            .on_change(move |next, _, cx| {
                                weak.update(cx, |v, cx| {
                                    v.set_from(&id, FieldValue::Bool(next), old.clone(), false, cx)
                                })
                                .ok();
                            }),
                        )
                        .into_any_element()
                }
                "multi_select" => {
                    let picked = match &value {
                        FieldValue::List(xs) => xs.clone(),
                        _ => Vec::new(),
                    };
                    let options = def.options.clone();
                    let words = options
                        .iter()
                        .map(|o| (option_label(o, cx), picked.contains(o)))
                        .collect();
                    let (weak, old) = (weak.clone(), value.clone());
                    Ticks::new(
                        SharedString::from(format!("v3-ticks-{}-{}", self.host.module.id, id)),
                        words,
                    )
                    .on_toggle(move |ix, on, _, cx| {
                        let Some(option) = options.get(ix) else {
                            return;
                        };
                        let mut xs = picked.clone();
                        if on {
                            if !xs.contains(option) {
                                xs.push(option.clone());
                            }
                        } else {
                            xs.retain(|x| x != option);
                        }
                        weak.update(cx, |v, cx| {
                            v.set_from(&id, FieldValue::List(xs), old.clone(), false, cx)
                        })
                        .ok();
                    })
                    .into_any_element()
                }
                "image" => {
                    let retained = text(&value);
                    let is_gone = self.images_loaded
                        && !retained.is_empty()
                        && !self.images.iter().any(|(aid, _)| aid == &retained);
                    if is_gone {
                        self.gone_image(&def, &retained, window, cx)
                    } else {
                        self.image(&def, &value, cx)
                    }
                }
                "entity_ref" => self.entry_ref(&def, &value, cx),
                _ => {
                    // One of a few: every option written out, the chosen one
                    // circled. A value no option has any more (the options
                    // or the template changed) stays chosen, by its own name.
                    let mut options: Vec<(String, SharedString)> = def
                        .options
                        .iter()
                        .map(|o| (o.clone(), option_label(o, cx)))
                        .collect();
                    let retained = text(&value);
                    if !retained.is_empty() && !options.iter().any(|(o, _)| *o == retained) {
                        options.push((retained.clone(), option_label(&retained, cx)));
                    }
                    let chosen = options.iter().position(|(o, _)| *o == retained);
                    let labels = options.iter().map(|(_, l)| l.clone()).collect();
                    let (weak, old) = (weak.clone(), value.clone());
                    Choices::new(
                        SharedString::from(format!("v3-choices-{}-{}", self.host.module.id, id)),
                        labels,
                        chosen.filter(|_| !retained.is_empty()),
                    )
                    .name(def.name.clone())
                    .on_pick(move |pick, _, cx| {
                        let next = match pick.and_then(|ix| options.get(ix)) {
                            Some((option, _)) => FieldValue::Text(option.clone()),
                            None => FieldValue::Null,
                        };
                        weak.update(cx, |v, cx| v.set_from(&id, next, old.clone(), false, cx))
                            .ok();
                    })
                    .into_any_element()
                }
            };
            let fkey = format!(
                "field:{}:{}:{}",
                self.host.entry, self.host.module.id, def.id
            );
            let lit = UsageFlash::strength_for(&[fkey.as_str(), def.id.as_str()], window, cx) > 0.0;
            let row_group =
                SharedString::from(format!("v3-field-row-{}-{}", self.host.module.id, def.id));
            let row_focused = focused;
            let return_focus = self.inputs.get(&def.id).map(|i| i.area.focus_handle(cx));
            let field_comments = self
                .host
                .page
                .book
                .v3()
                .map(|b| b.field_comments(&self.host.entry, &self.host.module.id, &def.id))
                .unwrap_or_default();
            let field_ul = dr_shell::comment_underline(
                SharedString::from(format!("v3-field-ul-{}-{}", self.host.module.id, def.id)),
                field_comments,
                self.host.page.workspace.clone(),
                cx,
            );
            let ws_action = self.host.page.workspace.clone();
            let entry_action = self.host.entry.clone();
            let mod_action = self.host.module.id.clone();
            let field_action = def.id.clone();
            let focus_action = return_focus.clone();
            let ws_click = self.host.page.workspace.clone();
            let entry_click = self.host.entry.clone();
            let mod_click = self.host.module.id.clone();
            let field_click = def.id.clone();
            let focus_click = return_focus;
            let comment_label = t(cx, dr_i18n::keys::v3_review::WRITE_COMMENT);
            // On a phone the value takes the button's room: a finger held on
            // the row writes the comment.
            let held = phone.then(|| {
                let (ws, entry, module, field) = (
                    ws_click.clone(),
                    entry_click.clone(),
                    mod_click.clone(),
                    field_click.clone(),
                );
                dr_ui::touch::on_hold(move |e, window, cx| {
                    let at = e.start_position;
                    ws.update(cx, |ws, cx| {
                        ws.open_part_composer(
                            &entry,
                            &module,
                            dr_workspace::dto::CommentPartDto::Field {
                                field: field.clone(),
                            },
                            Some(at),
                            None,
                            window,
                            cx,
                        );
                    })
                    .ok();
                })
            });
            let comment_btn = div()
                .id(SharedString::from(format!(
                    "v3-field-comment-{}-{}",
                    self.host.module.id, def.id
                )))
                .size(px(20.0))
                .mt(px(3.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::MD))
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(comment_label)
                .map(|el| {
                    if row_focused {
                        el
                    } else {
                        el.invisible()
                            .group_hover(row_group.clone(), |st| st.visible())
                    }
                })
                .hover(|st| st.bg(p.wash_hover()))
                .on_click(move |e, window, cx| {
                    cx.stop_propagation();
                    if let Some(ws) = ws_click.upgrade() {
                        let pos = e.position();
                        let entry = entry_click.clone();
                        let module = mod_click.clone();
                        let field = field_click.clone();
                        let ret = focus_click.clone();
                        ws.update(cx, |ws, cx| {
                            ws.open_part_composer(
                                &entry,
                                &module,
                                dr_workspace::dto::CommentPartDto::Field { field },
                                Some(pos),
                                ret,
                                window,
                                cx,
                            );
                        });
                    }
                })
                .child(dr_ui::sand::icon(Icon::CommentPlus, 12.0, p.ink(4).solid()));
            list = list.child(
                div()
                    .id(row_group.clone())
                    .group(row_group)
                    .relative()
                    .role(gpui::Role::Group)
                    .aria_label(def.name.clone())
                    .on_action(move |_: &dr_shell::NewComment, window, cx| {
                        cx.stop_propagation();
                        if let Some(ws) = ws_action.upgrade() {
                            let entry = entry_action.clone();
                            let module = mod_action.clone();
                            let field = field_action.clone();
                            let ret = focus_action.clone();
                            ws.update(cx, |ws, cx| {
                                ws.open_part_composer(
                                    &entry,
                                    &module,
                                    dr_workspace::dto::CommentPartDto::Field { field },
                                    None,
                                    ret,
                                    window,
                                    cx,
                                );
                            });
                        }
                    })
                    .children(held)
                    .flex()
                    .flex_row()
                    .gap(px(KEY_GAP))
                    // The room the flash's frame at rest took after the
                    // comment button (it takes none now, r1206).
                    .when(!phone, |el| el.pr(px(KEY_GAP)))
                    .when(phone && nth > 0, |el| {
                        el.pt(px(PHONE_ROW_PAD))
                            .border_t(px(surface::HAIRLINE))
                            .border_color(p.hairline())
                    })
                    .when(phone && nth + 1 < rows, |el| el.pb(px(PHONE_ROW_PAD)))
                    .items_start()
                    .child(
                        div()
                            .w(px(key_width))
                            .flex_none()
                            .font_role(Role::Index)
                            .type_px(s.label, WORDS.1)
                            .text_color(p.ink(4).solid())
                            .child(def.name),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(field)
                            .children(field_ul)
                            .children(self.error_messages.get(&def.id).map(|msg| {
                                div()
                                    .mt(px(4.0))
                                    .font_role(Role::Ui)
                                    .type_px(s.micro, s.line_micro)
                                    .text_color(p.danger.solid())
                                    .child(msg.clone())
                            }))
                            .children(self.errors.get(&def.id).map(|k| div().child(t(cx, *k))))
                            .children(
                                (self.errors.get(&def.id)
                                    == Some(&dr_i18n::keys::k4_pages::SAVE_FAILED))
                                .then(|| {
                                    let id = def.id.clone();
                                    dr_ui::components::Button::new(
                                        SharedString::from(format!("retry-field-{id}")),
                                        t(cx, dr_i18n::keys::markdown_share::RETRY),
                                    )
                                    .on_click(cx.listener(move |v, _, _, cx| v.retry(&id, cx)))
                                }),
                            ),
                    )
                    .when(!phone, |el| el.child(comment_btn))
                    .child(
                        SandFrame::new(
                            ElementId::Name(
                                format!("v3-field-sf-{}-{}", self.host.module.id, def.id).into(),
                            ),
                            lit,
                        )
                        .color(p.accent),
                    ),
            );
        }
        let menu = self
            .menu
            .clone()
            .and_then(|menu| self.render_menu(&menu, window, cx));
        list.font_role(Role::Prose)
            .text_color(p.ink(1).solid())
            .children(menu)
    }
}

impl TypedFields {
    /// An image field whose picture is in Recently Deleted or no longer in
    /// the book: its name struck through, with 「恢复」 when it can come back
    /// and 「清除」.
    fn gone_image(
        &self,
        def: &FieldDef,
        retained: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = Theme::of(window, cx).palette;
        let id = def.id.clone();
        let meta = self.raw_images.get(retained).cloned();
        let label = meta
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_else(|| retained.to_owned());
        let can_restore = meta.is_some();
        let restore_id = id.clone();
        let clear_id = id.clone();
        div()
            .id(SharedString::from(format!(
                "v3-image-gone-{}-{id}",
                self.host.module.id
            )))
            .px(px(12.0))
            .py(px(8.0))
            .rounded(px(radius::SM))
            .border(px(surface::HAIRLINE))
            .border_dashed()
            .border_color(p.ink(3).alpha(0.30))
            .bg(p.ink(1).alpha(0.02))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(10.0))
            .child(sand::icon(Icon::Image, 14.0, p.ink(3).solid()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_role(Role::Ui)
                    .text_color(p.ink(3).solid())
                    .line_through()
                    .truncate()
                    .child(label),
            )
            .children(can_restore.then(|| {
                Button::new(
                    SharedString::from(format!(
                        "v3-restore-image-{}-{}",
                        self.host.module.id, restore_id
                    )),
                    t(cx, keys::v5_files::RESTORE),
                )
                .small()
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.restore_image_field(&restore_id, cx);
                }))
            }))
            .child(
                Button::new(
                    SharedString::from(format!(
                        "v3-clear-image-{}-{}",
                        self.host.module.id, clear_id
                    )),
                    t(cx, keys::v5_files::CLEAR_FIELD),
                )
                .small()
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.clear_image_field(&clear_id, cx);
                })),
            )
            .into_any_element()
    }
}

impl Drafts for TypedFields {
    fn drain(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Drain {
        for id in self.inputs.keys().cloned().collect::<Vec<_>>() {
            self.flush(&id, cx);
        }
        for id in self.alias_inputs.keys().cloned().collect::<Vec<_>>() {
            self.take_alias(&id, cx);
        }
        if !self.writing.is_empty() || self.images_reading {
            return Drain::Pending;
        }
        if self.errors.is_empty() && self.is_settled() {
            return Drain::Ready;
        }
        let defs = &self.host.module.config.defs;
        let refused = defs.iter().find(|def| self.errors.contains_key(&def.id));
        let why = refused
            .and_then(|def| self.errors.get(&def.id))
            .filter(|why| **why != dr_i18n::keys::k4_pages::SAVE_FAILED);
        settlement::refused(
            &self.host.page.book,
            &self.host.entry,
            refused.map_or(&self.host.module.name, |def| &def.name),
            why.copied(),
            cx,
        )
    }

    fn rest(&mut self, cx: &mut Context<Self>) {
        let mut ready = Vec::new();
        for def in &self.host.module.config.defs {
            let Some(input) = self.inputs.get(&def.id).filter(|i| i.dirty) else {
                continue;
            };
            if input.area.read(cx).is_composing() {
                settlement::typed(cx);
            } else if parse(def, &input.draft).is_some() {
                ready.push(def.id.clone());
            }
        }
        for id in ready {
            self.flush(&id, cx);
        }
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.rest(cx);
        for id in self.alias_inputs.keys().cloned().collect::<Vec<_>>() {
            self.take_alias(&id, cx);
        }
    }
}

#[cfg(test)]
impl TypedFields {
    pub(crate) fn release_test_retry(&mut self, cx: &mut Context<Self>) {
        self.retry("text", cx);
    }
}
