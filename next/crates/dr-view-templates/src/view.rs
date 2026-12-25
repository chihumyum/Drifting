use std::{collections::BTreeMap, rc::Rc};

use dr_i18n::keys::template_editor as k;
use dr_i18n::keys::{self, common};
use dr_shell::{
    book::Book,
    nav::{Open, Target},
    pages::PageViewHost,
    t,
};
use dr_ui::{
    Theme,
    components::color,
    components::overlay::{self, Layer, Place},
    components::{
        Button, Choice, ColorSwatch, Dialog, Menu, MenuItem, SectionHeader, Select, Switch,
        scroll_y,
    },
    fonts::Role,
    input::{FieldEvent, TextArea, TextField},
    sand::{self, Icon},
    style::DrStyled as _,
};
use dr_workspace::commands::v3::types::*;
use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, EntityId, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::model;
mod custom;
mod guidance;
mod levels;
mod phone;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Binding {
    Name,
    Color,
    ModuleName(String),
    FieldName(String, String),
    Options(String, String),
    DefaultValue(String, String),
    ProseBoilerplate(String),
    AgentName,
    AgentDescription,
    AgentInstructions,
    ModuleInstructions(String),
    ActionName(String),
}
impl Binding {
    fn value(&self, t: &EntryTemplate) -> String {
        match self {
            Self::Name => t.name.clone(),
            Self::Color => t.color.clone().unwrap_or_default(),
            Self::AgentName => t.agent.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
            Self::AgentDescription => t
                .agent
                .as_ref()
                .map(|a| a.description.clone())
                .unwrap_or_default(),
            Self::AgentInstructions => t
                .agent
                .as_ref()
                .map(|a| a.instructions.clone())
                .unwrap_or_default(),
            Self::ModuleInstructions(id) => t
                .modules
                .iter()
                .find(|m| &m.id == id)
                .and_then(|m| m.agent.as_ref())
                .map(|a| a.instructions.clone())
                .unwrap_or_default(),
            Self::ActionName(id) => t
                .verbs
                .iter()
                .find(|v| &v.id == id)
                .map(|v| v.name.clone())
                .unwrap_or_default(),
            Self::ModuleName(id) => t
                .modules
                .iter()
                .find(|m| &m.id == id)
                .map(|m| m.name.clone())
                .unwrap_or_default(),
            Self::FieldName(m, f) | Self::Options(m, f) | Self::DefaultValue(m, f) => t
                .modules
                .iter()
                .find(|x| &x.id == m)
                .and_then(|m| m.config.defs.iter().find(|x| &x.id == f))
                .map(|f| match self {
                    Self::Options(..) => f.options.join("\n"),
                    Self::DefaultValue(..) => match f.default_value.as_ref() {
                        Some(FieldValue::Text(s)) => s.clone(),
                        Some(FieldValue::Number(n)) => n.to_string(),
                        Some(FieldValue::Bool(b)) => b.to_string(),
                        Some(FieldValue::List(xs)) => xs.join("\n"),
                        _ => String::new(),
                    },
                    _ => f.name.clone(),
                })
                .unwrap_or_default(),
            Self::ProseBoilerplate(_) => String::new(),
        }
    }
    fn set(&self, t: &mut EntryTemplate, value: String) {
        match self {
            Self::Name => t.name = value,
            Self::Color => t.color = (!value.trim().is_empty()).then_some(value),
            Self::AgentName | Self::AgentDescription | Self::AgentInstructions => {
                let agent = t.agent.get_or_insert_with(TemplateAgentConfig::default);
                match self {
                    Self::AgentName => agent.name = value,
                    Self::AgentDescription => agent.description = value,
                    _ => agent.instructions = value,
                };
            }
            Self::ModuleInstructions(id) => {
                if let Some(module) = t.modules.iter_mut().find(|m| &m.id == id) {
                    let agent = module.agent.get_or_insert_with(|| ModuleAgentConfig {
                        writable: true,
                        ..ModuleAgentConfig::default()
                    });
                    agent.instructions = value;
                }
            }
            Self::ActionName(id) => {
                if let Some(verb) = t.verbs.iter_mut().find(|v| &v.id == id) {
                    verb.name = value;
                }
            }
            Self::ModuleName(id) => {
                if let Some(m) = t.modules.iter_mut().find(|m| &m.id == id) {
                    m.name = value.clone();
                    if m.kind == "fields" && m.config.defs.len() == 1 {
                        m.config.defs[0].name = value;
                    }
                }
            }
            Self::FieldName(m, f) | Self::Options(m, f) | Self::DefaultValue(m, f) => {
                if let Some(f) = t
                    .modules
                    .iter_mut()
                    .find(|x| &x.id == m)
                    .and_then(|m| m.config.defs.iter_mut().find(|x| &x.id == f))
                {
                    match self {
                        Self::Options(..) => {
                            f.options = value
                                .lines()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned)
                                .collect();
                        }
                        Self::DefaultValue(..) => {
                            let trimmed = value.trim();
                            f.default_value = if trimmed.is_empty() {
                                None
                            } else if f.field_type == "number" {
                                trimmed
                                    .parse::<f64>()
                                    .ok()
                                    .filter(|n| n.is_finite())
                                    .map(FieldValue::Number)
                            } else {
                                Some(FieldValue::Text(value))
                            };
                        }
                        _ => {
                            f.name = value;
                        }
                    }
                }
            }
            Self::ProseBoilerplate(_) => {}
        }
    }
}
enum Input {
    Line(Entity<TextField>, Subscription),
    Area(Entity<TextArea>, Subscription),
}
#[derive(Clone)]
enum Picker {
    Add,
}
#[derive(Clone)]
struct ModuleDrag {
    owner: EntityId,
    module: String,
}
struct Ghost(SharedString);
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().p(px(8.)).ui_root().child(self.0.clone())
    }
}

pub struct TemplateEditor {
    /// In the structure's floating panel (`kernel-v5.md` §9).
    compact: Option<dr_shell::v3::CompactTemplate>,
    full_after_save: Option<gpui::AnyWindowHandle>,
    /// What a phone shows of it (`view/phone.rs`).
    phone: phone::Phone,
    host: PageViewHost,
    base: Option<EntryTemplate>,
    draft: EntryTemplate,
    creating: bool,
    /// A new template as it was made: until the draft differs from it the
    /// author has changed nothing, and nothing is stored.
    initial: Option<EntryTemplate>,
    /// The panel was left while a save was on its way: store what came
    /// after it once it lands.
    settle_after_save: bool,
    inputs: BTreeMap<Binding, Input>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    picker: Option<(Picker, gpui::Point<gpui::Pixels>)>,
    /// The mark picker (`kernel-v5.md` §8) and where it opened.
    marks: Option<(
        Entity<dr_shell::v3::mark::MarkPicker>,
        gpui::Point<gpui::Pixels>,
    )>,
    saving: bool,
    error: Option<bool>, // true: concurrent edit; false: command refused or storage failure
    preview_open: bool,
    preview_cache: crate::preview::Cache,
    preview_task: Option<gpui::Task<()>>,
    /// My modules (`custom_module.list`, CM3): the 「添加模块」 menu's
    /// section, and which of the template's modules follow them.
    my_modules: Option<Vec<dr_workspace::commands::v3::custom_module::ModuleSummary>>,
    /// Template prose boilerplate per prose module (`template:<book>/<tpl>/<mod>`).
    base_prose: BTreeMap<String, String>,
    draft_prose: BTreeMap<String, String>,
    _my_modules: Option<dr_store::LibrarySubscription>,
    _book: Option<Subscription>,
}
impl Focusable for TemplateEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub fn type_label(kind: &str, cx: &App) -> SharedString {
    let key = match kind {
        "prose" => k::PROSE,
        "fields" => k::FIELDS,
        "kv" => k::KV,
        "patches" => k::PATCHES,
        "plot_grid" => k::PLOT_GRID,
        "children" => k::CHILDREN,
        "members" => dr_i18n::keys::v3_shell::ATTACHED_ENTRIES,
        "media" => k::MEDIA,
        // A custom module (`custom-modules.md` §7, §9): the row says 「模块」
        // until the template editor learns to tell 「我的模块」 apart (CM3).
        "custom" => k::MODULES,
        "text" => k::TEXT,
        "long_text" => k::LONG_TEXT,
        "number" => k::NUMBER,
        "date" => k::DATE,
        "select" => k::SELECT,
        "multi_select" => k::MULTI_SELECT,
        "image" => k::IMAGE,
        "entity_ref" => k::ENTITY_REF,
        "aliases" => k::ALIASES,
        _ => return kind.to_owned().into(),
    };
    t(cx, key)
}

impl TemplateEditor {
    pub fn new(
        host: PageViewHost,
        template: Option<EntryTemplate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let creating = template.is_none();
        let draft = template.clone().unwrap_or_else(|| Self::new_draft(cx));
        let initial = creating.then(|| draft.clone());
        let mut this = Self {
            compact: None,
            full_after_save: None,
            phone: phone::Phone::default(),
            host,
            base: template,
            draft,
            creating,
            initial,
            settle_after_save: false,
            inputs: BTreeMap::new(),
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            picker: None,
            marks: None,
            saving: false,
            error: None,
            preview_open: false,
            preview_cache: crate::preview::Cache::default(),
            preview_task: None,
            my_modules: None,
            base_prose: BTreeMap::new(),
            draft_prose: BTreeMap::new(),
            _my_modules: None,
            _book: None,
        };
        this.listen_my_modules(cx);
        if !this.creating {
            this.load_prose_templates(cx);
        }
        if let Some(workspace) = this.host.workspace.upgrade() {
            this._book = Some(
                cx.observe_in(&workspace, window, |this, workspace, window, cx| {
                    let book = workspace.read(cx).book.clone();
                    if Rc::ptr_eq(&book, &this.host.book) {
                        return;
                    }
                    this.follow(book, window, cx);
                }),
            );
        }
        this
    }
    pub(crate) fn new_draft(cx: &App) -> EntryTemplate {
        let mut draft = model::blank(t(cx, common::UNTITLED).to_string());
        model::add_module(
            &mut draft,
            model::module("prose", type_label("prose", cx).to_string()),
        );
        draft
    }

    pub(crate) fn compact(mut self, host: dr_shell::v3::CompactTemplate) -> Self {
        self.compact = Some(host);
        self
    }

    /// 「完整编辑」: what is in the panel is stored first (a new template
    /// with it), then its full editor opens.
    fn show_full_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.full_after_save = Some(window.window_handle());
        if self.dirty() {
            self.save(cx);
        } else {
            self.open_full_if_asked(cx);
        }
    }

    fn open_full_if_asked(&mut self, cx: &mut Context<Self>) {
        if self.creating || self.saving || self.error.is_some() || self.dirty() {
            return;
        }
        if let Some(window) = self.full_after_save.take()
            && let Some(full) = self.compact.as_ref().map(|c| c.full.clone())
        {
            let id = self.draft.id.clone();
            cx.defer(move |cx| {
                let _ = window.update(cx, |_, window, cx| full(id, window, cx));
            });
        }
    }

    /// Whether the author changed anything: a new template counts as
    /// changed once it differs from how it was made.
    pub fn touched(&self) -> bool {
        match &self.initial {
            Some(initial) if self.creating => &self.draft != initial,
            _ => self.dirty(),
        }
    }

    /// The scroll of what lies under the head, which the wheel over the
    /// desk beside the full editor's page moves too (r1205 F2).
    pub(crate) fn body_scroll(&self) -> gpui::ScrollHandle {
        self.scroll.clone()
    }

    /// The structure's panel is taken away: what the author changed is
    /// stored, as an in-place field stores what it holds when it is left;
    /// a name left empty goes back to the stored one. Untouched, nothing
    /// is written (a new template leaves nothing behind).
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        if self.saving {
            self.settle_after_save = true;
            return;
        }
        if self.draft.name.trim().is_empty()
            && let Some(stored) = self.base.as_ref().or(self.initial.as_ref())
        {
            self.draft.name = stored.name.clone();
        }
        if self.touched() {
            self.save(cx);
        }
    }

    /// Esc in one of the panel's fields: it shows what is stored again
    /// (the in-place fields' convention; a write already on its way stays),
    /// and the panel closes.
    fn cancel_field(&mut self, binding: &Binding, window: &mut Window, cx: &mut Context<Self>) {
        let Some(close) = self.compact.as_ref().map(|c| c.close.clone()) else {
            return;
        };
        if !self.saving
            && let Some(stored) = self.base.as_ref().or(self.initial.as_ref())
        {
            let value = binding.value(stored);
            binding.set(&mut self.draft, value.clone());
            match self.inputs.get(binding) {
                Some(Input::Line(field, _)) => field.update(cx, |f, cx| f.set_text(value, cx)),
                Some(Input::Area(field, _)) => field.update(cx, |f, cx| f.set_text(value, cx)),
                None => {}
            }
        }
        cx.notify();
        window.defer(cx, move |window, cx| close(window, cx));
    }

    pub fn draft(&self) -> &EntryTemplate {
        &self.draft
    }
    pub fn is_saving(&self) -> bool {
        self.saving
    }
    pub fn dirty(&self) -> bool {
        self.base.as_ref() != Some(&self.draft) || self.prose_dirty()
    }

    fn prose_dirty(&self) -> bool {
        self.draft
            .modules
            .iter()
            .filter(|m| m.kind == "prose")
            .any(|m| {
                let d = self
                    .draft_prose
                    .get(&m.id)
                    .map(String::as_str)
                    .unwrap_or("");
                let b = self.base_prose.get(&m.id).map(String::as_str).unwrap_or("");
                d != b
            })
    }

    fn load_prose_templates(&mut self, cx: &mut Context<Self>) {
        let lib = self.host.library.clone();
        let book = self.host.book_id.clone();
        let owner = self.draft.id.clone();
        let mods: Vec<String> = self
            .draft
            .modules
            .iter()
            .filter(|m| m.kind == "prose")
            .map(|m| m.id.clone())
            .collect();
        if mods.is_empty() {
            return;
        }
        let task = cx.background_spawn(async move {
            let mut out = BTreeMap::new();
            for mid in mods {
                if let Ok(resp) = lib.call(
                    &dr_workspace::Actor::User,
                    "module.read_prose",
                    serde_json::json!({
                        "book": book,
                        "owner": owner,
                        "module": mid,
                        "template": true,
                    }),
                ) && let Some(paras) = resp["output"]["paragraphs"].as_array()
                {
                    let text: String = paras
                        .iter()
                        .filter_map(|p| p["text"].as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.is_empty() {
                        out.insert(mid, text);
                    }
                }
            }
            out
        });
        cx.spawn(async move |this, cx| {
            let loaded = task.await;
            let _ = this.update(cx, |this, cx| {
                for (mid, text) in loaded {
                    let untouched = this.draft_prose.get(&mid) == this.base_prose.get(&mid);
                    this.base_prose.insert(mid.clone(), text.clone());
                    if untouched {
                        this.draft_prose.insert(mid, text);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn follow(&mut self, book: Rc<Book>, window: &Window, cx: &mut Context<Self>) {
        if book.id != self.host.book_id {
            // Built-in template ids repeat between books. Never merge another
            // book's template into this host's draft, even during navigation.
            self.preview_task = None;
            self.preview_cache = crate::preview::Cache::default();
            self.host.book = book;
            cx.notify();
            return;
        }
        if !self.creating
            && !self.saving
            && let Some(remote) = book.v3().and_then(|v| v.template(&self.draft.id))
            && let Some(base) = &self.base
        {
            let held = self.inputs.iter().any(|(binding, input)| {
                let active = match input {
                    Input::Line(field, _) => {
                        field.read(cx).is_composing() || field.focus_handle(cx).is_focused(window)
                    }
                    Input::Area(field, _) => {
                        field.read(cx).is_composing() || field.focus_handle(cx).is_focused(window)
                    }
                };
                active && binding.value(remote) != binding.value(base)
            });
            if held {
                self.error = Some(true);
            } else {
                match model::reconcile(base, &self.draft, remote) {
                    Ok(draft) => {
                        self.base = Some(remote.clone());
                        self.draft = draft;
                    }
                    Err(_) => self.error = Some(true),
                }
            }
        }
        self.host.book = book;
        self.finish_create(cx);
        cx.notify();
    }

    fn finish_create(&mut self, cx: &mut Context<Self>) {
        if self.creating
            && self.base.is_some()
            && !self.dirty()
            && self
                .host
                .book
                .v3()
                .is_some_and(|book| book.template(&self.draft.id).is_some())
        {
            self.creating = false;
            self.initial = None;
            // In the structure's panel the editor stays where it is.
            if let Some(created) = self.compact.as_ref().map(|c| c.created.clone()) {
                created(self.draft.id.clone(), cx);
                self.open_full_if_asked(cx);
                return;
            }
            let workspace = self.host.workspace.clone();
            let id = self
                .draft
                .id
                .parse()
                .expect("command validated template id");
            let editor = cx.entity_id();
            dr_shell::dialogs::hide(cx, editor);
            cx.defer(move |cx| {
                let _ =
                    workspace.update(cx, |ws, cx| ws.open(Target::Template(id), Open::KEEP, cx));
            });
        }
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        if let Some(remote) = self
            .host
            .book
            .v3()
            .and_then(|book| book.template(&self.draft.id))
        {
            self.base = Some(remote.clone());
            self.draft = remote.clone();
            self.inputs.clear();
            self.error = None;
            cx.notify();
        }
    }

    fn field(
        &mut self,
        binding: Binding,
        label: SharedString,
        multiline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = match &binding {
            Binding::ProseBoilerplate(mid) => {
                self.draft_prose.get(mid).cloned().unwrap_or_default()
            }
            _ => binding.value(&self.draft),
        };
        if !self.inputs.contains_key(&binding) {
            let id: SharedString = format!("k5-{:?}", binding).into();
            let which = binding.clone();
            let input = if multiline {
                let framed = !self.on_phone(cx);
                let field = cx.new(|cx| {
                    let area = TextArea::new(id, window, cx).with_text(value.clone());
                    // A phone writes on the card itself.
                    if framed { area.framed(2.) } else { area }
                });
                let sub = cx.subscribe_in(
                    &field,
                    window,
                    move |this, _, event: &FieldEvent, window, cx| match event {
                        FieldEvent::Changed(value) => {
                            if let Binding::ProseBoilerplate(mid) = &which {
                                this.draft_prose.insert(mid.clone(), value.clone());
                            } else {
                                which.set(&mut this.draft, value.clone());
                            }
                            cx.notify();
                        }
                        FieldEvent::Cancelled => this.cancel_field(&which, window, cx),
                        _ => {}
                    },
                );
                Input::Area(field, sub)
            } else {
                let from_start = self.on_phone(cx);
                let field = cx.new(|cx| {
                    let mut line = TextField::new(id, window, cx)
                        .bare()
                        .with_text(value.clone());
                    // A phone's line is shorter than most of these: it is
                    // read from its beginning.
                    if from_start {
                        line.move_caret(0, cx);
                    }
                    line
                });
                let sub = cx.subscribe_in(
                    &field,
                    window,
                    move |this, _, event: &FieldEvent, window, cx| match event {
                        FieldEvent::Changed(value) => {
                            if let Binding::ProseBoilerplate(mid) = &which {
                                this.draft_prose.insert(mid.clone(), value.clone());
                            } else {
                                which.set(&mut this.draft, value.clone());
                            }
                            cx.notify();
                        }
                        FieldEvent::Cancelled => this.cancel_field(&which, window, cx),
                        _ => {}
                    },
                );
                Input::Line(field, sub)
            };
            self.inputs.insert(binding.clone(), input);
        }
        let view = match &self.inputs[&binding] {
            Input::Line(field, _subscription) => {
                let input = field.read(cx);
                if input.text() != value
                    && !input.is_composing()
                    && !input.focus_handle(cx).is_focused(window)
                {
                    field.update(cx, |f, cx| f.set_text(value, cx));
                }
                field.clone().into_any_element()
            }
            Input::Area(field, _subscription) => {
                let input = field.read(cx);
                if input.text() != value
                    && !input.is_composing()
                    && !input.focus_handle(cx).is_focused(window)
                {
                    field.update(cx, |f, cx| f.set_text(value, cx));
                }
                field.clone().into_any_element()
            }
        };
        // Inputs retain dr-ui's IME and caret handling. The named wrapper also
        // makes this real input reachable through the shared debug bridge.
        let selector = format!("k5-input-{binding:?}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .role(gpui::Role::TextInput)
            .aria_label(label)
            .min_w(px(80.))
            .flex_1()
            .child(view)
            .into_any_element()
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving || !self.dirty() {
            return;
        }
        if self
            .host
            .workspace
            .upgrade()
            .is_none_or(|workspace| workspace.read(cx).book_id != self.host.book_id)
        {
            self.error = Some(true);
            cx.notify();
            return;
        }
        self.saving = true;
        self.error = None;
        let (lib, book, base, draft) = (
            self.host.library.clone(),
            self.host.book_id.clone(),
            self.base.clone(),
            self.draft.clone(),
        );
        let submitted = draft.clone();
        let workspace = self.host.workspace.clone();
        let template_id = draft.id.parse::<dr_model::id::EntryTemplateId>().ok();
        if let Some(id) = &template_id {
            let _ = workspace.update(cx, |ws, cx| ws.template_saving(id, true, cx));
        }
        let prose_writes: Vec<(String, String)> = self
            .draft
            .modules
            .iter()
            .filter(|m| m.kind == "prose")
            .filter_map(|m| {
                let d = self
                    .draft_prose
                    .get(&m.id)
                    .map(String::as_str)
                    .unwrap_or("");
                let b = self.base_prose.get(&m.id).map(String::as_str).unwrap_or("");
                (d != b).then(|| (m.id.clone(), d.to_owned()))
            })
            .collect();
        let submitted_prose = prose_writes.clone();
        let task = cx.background_spawn(async move {
            let saved = model::save(&lib, &book, base.as_ref(), &draft)?;
            for (mid, text) in &prose_writes {
                let paragraphs: Vec<serde_json::Value> = if text.is_empty() {
                    Vec::new()
                } else {
                    text.lines()
                        .map(|line| serde_json::json!({ "text": line }))
                        .collect()
                };
                lib.call(
                    &dr_workspace::Actor::User,
                    "module.set_prose",
                    serde_json::json!({
                        "book": book,
                        "owner": saved.id,
                        "module": mid,
                        "template": true,
                        "paragraphs": paragraphs,
                    }),
                )?;
            }
            Ok::<_, dr_workspace::WsError>(saved)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            if let Some(id) = &template_id {
                let _ = workspace.update(cx, |ws, cx| ws.template_saving(id, false, cx));
            }
            let failed = result.is_err();
            let gone = this
                .update(cx, |this, cx| {
                    this.saving = false;
                    match result {
                        Ok(saved) => {
                            for (mid, text) in &submitted_prose {
                                this.base_prose.insert(mid.clone(), text.clone());
                            }
                            match model::reconcile(&submitted, &this.draft, &saved) {
                                Ok(draft) => this.draft = draft,
                                Err(_) => this.error = Some(true),
                            }
                            this.base = Some(saved.clone());
                            this.finish_create(cx);
                            this.open_full_if_asked(cx);
                            this.close_if_asked(cx);
                            if std::mem::take(&mut this.settle_after_save) {
                                this.settle(cx);
                            }
                        }
                        Err(error) => {
                            this.full_after_save = None;
                            this.phone.close_after_save = None;
                            this.settle_after_save = false;
                            this.error = Some(matches!(error, dr_workspace::WsError::Conflict(_)))
                        }
                    }
                    cx.notify();
                })
                .is_err();
            // Stored as the panel closed and the editor went with it: a
            // refusal still reaches the author.
            if gone && failed {
                let _ =
                    workspace.update(cx, |ws, cx| ws.toast_error(t(cx, common::SAVE_FAILED), cx));
            }
        })
        .detach();
        cx.notify();
    }

    fn show_picker(&mut self, picker: Picker, window: &Window, cx: &mut Context<Self>) {
        self.picker = Some((picker, window.mouse_position()));
        cx.notify();
    }
    /// What can be added: any template takes any module, 「下面的条目」 once.
    fn addable(&self) -> Vec<&'static str> {
        model::MODULES
            .iter()
            .chain(model::FIELDS)
            .copied()
            .filter(|kind| *kind != "children" || !model::has_children_module(&self.draft))
            .collect()
    }
    fn add_module(&mut self, kind: &str, cx: &App) {
        model::add_module(
            &mut self.draft,
            model::module(kind, type_label(kind, cx).to_string()),
        );
    }
    fn set_field_type(&mut self, module: &str, field: &str, kind: &str) {
        let Some(module) = self.draft.modules.iter_mut().find(|m| m.id == module) else {
            return;
        };
        let Some(def) = module.config.defs.iter_mut().find(|f| f.id == field) else {
            return;
        };
        def.field_type = kind.to_owned();
        if kind == "aliases" {
            module.config.aliases_field = Some(field.to_owned());
        } else if module.config.aliases_field.as_deref() == Some(field) {
            module.config.aliases_field = None;
        }
    }
    fn picker(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (which, at) = self.picker.clone()?;
        let values: Vec<&str> = match which {
            Picker::Add => self.addable(),
        };
        let mut menu = Menu::new("k5-picker");
        for value in values {
            let label = match which {
                Picker::Add => type_label(value, cx),
            };
            let value = value.to_owned();
            menu = menu.item(
                MenuItem::new(
                    SharedString::from(format!("k5-pick-{value}")),
                    Icon::Plus,
                    label,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.add_module(&value, cx);
                    this.picker = None;
                    cx.notify();
                })),
            );
        }
        let theme = Theme::of(window, cx);
        menu = self.my_modules_menu(menu, &theme, cx);
        let list = scroll_y("k5-menu-scroll")
            .max_h(px(560.))
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.picker = None;
                cx.notify();
            }))
            .child(menu);
        Some(if self.in_dialog() {
            overlay::float_in_dialog(Place::Point(at), list).into_any_element()
        } else {
            overlay::float(Place::Point(at), Layer::Popover, list).into_any_element()
        })
    }

    /// Opens the mark picker: a sand mark or one character (`kernel-v5.md`
    /// §8). A template has no mark to fall back to, so it offers none.
    fn show_marks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = window.mouse_position();
        let on_phone = self.on_phone(cx);
        let pick = cx.entity().downgrade();
        let dismiss = cx.entity().downgrade();
        let picker = cx.new(|cx| {
            let picker = dr_shell::v3::mark::MarkPicker::new(
                self.draft.id.clone(),
                self.draft.mark.clone(),
                false,
                move |mark, _, cx| {
                    let _ = pick.update(cx, |this, cx| {
                        if mark.is_some() {
                            this.draft.mark = mark;
                        }
                        this.marks = None;
                        cx.notify();
                    });
                },
                move |_, cx| {
                    let _ = dismiss.update(cx, |this, cx| {
                        this.marks = None;
                        cx.notify();
                    });
                },
                window,
                cx,
            );
            if on_phone { picker.on_sheet() } else { picker }
        });
        self.marks = Some((picker, at));
        cx.notify();
    }
    fn mark_picker(&self) -> Option<AnyElement> {
        let (picker, at) = self.marks.clone()?;
        Some(if self.in_dialog() {
            overlay::float_in_dialog(Place::Point(at), picker).into_any_element()
        } else {
            overlay::float(Place::Point(at), Layer::Popover, picker).into_any_element()
        })
    }

    /// Whether the save button takes a press.
    fn can_save(&self) -> bool {
        !self.saving
            && self.dirty()
            && !self.draft.name.trim().is_empty()
            && self
                .host
                .book
                .v3()
                .is_some_and(|book| model::validate_actions(&self.draft, &book.templates).is_ok())
    }

    /// While creating, the editor sits in the 「新建模板」 dialog: its menus
    /// and the lists of its selects float above that dialog.
    fn in_dialog(&self) -> bool {
        self.creating && self.compact.is_none()
    }

    /// A select of this editor ([`Self::in_dialog`]).
    fn select(&self, id: impl Into<ElementId>, choices: Vec<Choice>, selected: usize) -> Select {
        let select = Select::new(id, choices, selected);
        if self.in_dialog() {
            select.in_dialog()
        } else {
            select
        }
    }

    fn module_row(
        &mut self,
        module: &ModuleSpec,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let rail = theme.density.rail();
        let mid = module.id.clone();
        let owner = cx.entity_id();
        let label: SharedString = module.name.clone().into();
        let drag_label = label.clone();
        let before = mid.clone();
        let remove = mid.clone();
        let mut row = div()
            .id(SharedString::from(format!("k5-module-{mid}")))
            .role(gpui::Role::Group)
            .aria_label(label.clone())
            .flex()
            .flex_col()
            .gap(px(rail.card_pad_y))
            .py(px(rail.item_gap))
            .drag_over::<ModuleDrag>(move |s, _, _, _| s.bg(p.wash_accent()))
            .on_drop(cx.listener(move |this, drag: &ModuleDrag, _, cx| {
                if drag.owner == owner {
                    model::move_module(&mut this.draft, &drag.module, Some(&before));
                    cx.notify();
                }
            }));
        let name = self.field(
            Binding::ModuleName(mid.clone()),
            t(cx, k::MODULE_NAME),
            false,
            window,
            cx,
        );
        row = row.child(
            div()
                .flex()
                .items_center()
                .gap(px(rail.card_pad_y))
                .child(
                    div()
                        .id(SharedString::from(format!("k5-grip-{mid}")))
                        .role(gpui::Role::Button)
                        .aria_label(format!("{} · {}", t(cx, k::REORDER), module.name))
                        .cursor_grab()
                        .on_drag(
                            ModuleDrag {
                                owner,
                                module: mid.clone(),
                            },
                            move |_, _, _, cx| cx.new(|_| Ghost(drag_label.clone())),
                        )
                        .child(sand::icon(Icon::Grip, 14., theme.palette.ink(4).solid())),
                )
                .child(name)
                .child(if module.kind == "custom" {
                    self.custom_kind(module, cx)
                } else {
                    type_label(&module.kind, cx)
                })
                .children(if module.kind == "custom" {
                    self.custom_link(module, cx)
                } else {
                    None
                })
                .child(
                    Button::new(
                        SharedString::from(format!("k5-remove-{mid}")),
                        t(cx, common::DELETE),
                    )
                    .small()
                    .text()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.draft.modules.retain(|m| m.id != remove);
                        cx.notify();
                    })),
                ),
        );
        if module.kind == "prose" {
            let on = module.config.in_book;
            let entity = cx.entity();
            let target = mid.clone();
            let switch_label = t(cx, k::IN_BOOK);
            row = row.child(
                div()
                    .pl(px(22.))
                    .flex()
                    .items_center()
                    .gap(px(rail.pad_x))
                    .child(
                        div()
                            .id(SharedString::from(format!("k5-in-book-toggle-{mid}")))
                            .role(gpui::Role::CheckBox)
                            .aria_label(switch_label.clone())
                            .aria_toggled(if on {
                                gpui::Toggled::True
                            } else {
                                gpui::Toggled::False
                            })
                            .child(
                                Switch::new(
                                    SharedString::from(format!("k5-in-book-switch-{mid}")),
                                    on,
                                )
                                .on_change(move |value, _, cx| {
                                    entity.update(cx, |this, cx| {
                                        if let Some(m) =
                                            this.draft.modules.iter_mut().find(|m| m.id == target)
                                        {
                                            m.config.in_book = value;
                                            cx.notify();
                                        }
                                    })
                                }),
                            ),
                    )
                    .child(switch_label),
            );
            if self.compact.is_none() {
                let bp = self.field(
                    Binding::ProseBoilerplate(mid.clone()),
                    t(cx, k::DEFAULT_PROSE),
                    true,
                    window,
                    cx,
                );
                row = row.child(
                    div()
                        .pl(px(22.))
                        .pt(px(rail.row_gap))
                        .flex()
                        .flex_col()
                        .gap(px(rail.row_gap))
                        .child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(theme.scale.caption, theme.scale.line_caption)
                                .text_color(p.ink(3).solid())
                                .child(t(cx, k::DEFAULT_PROSE)),
                        )
                        .child(
                            div()
                                .font_role(Role::Ui)
                                .type_px(theme.scale.caption, theme.scale.line_caption)
                                .text_color(p.ink(4).solid())
                                .child(t(cx, k::DEFAULT_PROSE_HINT)),
                        )
                        .child(bp),
                );
            }
        }
        for field in &module.config.defs {
            let fid = field.id.clone();
            let mut types = model::FIELDS.to_vec();
            if !types.contains(&field.field_type.as_str()) {
                types.push(&field.field_type);
            }
            let selected = types
                .iter()
                .position(|ty| *ty == field.field_type)
                .unwrap_or(0);
            let options = types
                .iter()
                .map(|ty| Choice::plain(type_label(ty, cx)))
                .collect();
            let types: Vec<String> = types.into_iter().map(str::to_owned).collect();
            let (m, f) = (mid.clone(), fid.clone());
            let entity = cx.entity();
            let name = self.field(
                Binding::FieldName(mid.clone(), fid.clone()),
                t(cx, k::FIELD_NAME),
                false,
                window,
                cx,
            );
            row = row.child(
                div()
                    .pl(px(22.))
                    .flex()
                    .items_center()
                    .gap(px(rail.card_pad_y))
                    .child(name)
                    .child(
                        self.select(
                            SharedString::from(format!("k5-field-type-{mid}-{fid}")),
                            options,
                            selected,
                        )
                        .on_change(move |ix, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.set_field_type(&m, &f, &types[ix]);
                                cx.notify();
                            })
                        }),
                    ),
            );
            if matches!(field.field_type.as_str(), "select" | "multi_select") {
                let input = self.field(
                    Binding::Options(mid.clone(), fid.clone()),
                    t(cx, k::OPTIONS),
                    true,
                    window,
                    cx,
                );
                row = row.child(div().pl(px(22.)).child(t(cx, k::OPTIONS)).child(input));
            }
            if self.compact.is_none()
                && matches!(
                    field.field_type.as_str(),
                    "text" | "long_text" | "number" | "date" | "select"
                )
            {
                let def_input = self.field(
                    Binding::DefaultValue(mid.clone(), fid),
                    t(cx, k::DEFAULT_VALUE),
                    field.field_type == "long_text",
                    window,
                    cx,
                );
                row = row.child(
                    div()
                        .pl(px(22.))
                        .flex()
                        .items_center()
                        .gap(px(rail.card_pad_y))
                        .child(
                            div()
                                .flex_none()
                                .font_role(Role::Ui)
                                .type_px(theme.scale.caption, theme.scale.line_caption)
                                .text_color(p.ink(3).solid())
                                .child(t(cx, k::DEFAULT_VALUE)),
                        )
                        .child(def_input),
                );
            }
        }
        row.into_any_element()
    }
}

impl Render for TemplateEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.on_phone(cx) {
            return self.render_phone(window, cx);
        }
        let theme = Theme::of(window, cx);
        let p = theme.palette;
        let (page_space, rail) = (theme.density.page(), theme.density.rail());
        let name = self.field(Binding::Name, t(cx, k::TEMPLATE_NAME), false, window, cx);
        let compact = self.compact.is_some();
        let color =
            (!compact).then(|| self.field(Binding::Color, t(cx, k::COLOR), false, window, cx));
        let mark = dr_shell::book::v3::mark(self.draft.mark.as_deref(), &self.draft.id);
        let parsed_color = self.draft.color.as_deref().and_then(color::parse_hex);
        let save = Button::new("k5-save", t(cx, common::SAVE))
            .small()
            .primary()
            .busy(self.saving)
            .disabled(!self.can_save())
            .on_click(cx.listener(|this, _, _, cx| this.save(cx)));
        let mut mark_symbol = sand::KindMark::new("k5-mark-symbol", mark).scale(1.5);
        if let Some(rgb) = parsed_color {
            mark_symbol = mark_symbol.color(rgb);
        }
        let head = div()
            .debug_selector(|| "k5-head".into())
            .flex()
            .items_center()
            .gap(px(rail.pad_x))
            .py(px(page_space.row_pad_y + 1.0))
            .child(
                div()
                    .id("k5-mark")
                    .role(gpui::Role::Button)
                    .aria_label(t(cx, k::MARK))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, w, cx| this.show_marks(w, cx)))
                    .child(mark_symbol),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .type_px(theme.scale.title + 8.0, theme.scale.line_title + 14.0)
                    .child(name),
            )
            .child(
                div()
                    .id("k5-status")
                    .role(gpui::Role::Status)
                    .aria_label(t(
                        cx,
                        if self.saving {
                            common::SAVING
                        } else if self.dirty() {
                            k::UNSAVED
                        } else {
                            k::SAVED
                        },
                    ))
                    .text_color(p.ink(4).solid())
                    .child(t(
                        cx,
                        if self.saving {
                            common::SAVING
                        } else if self.dirty() {
                            k::UNSAVED
                        } else {
                            k::SAVED
                        },
                    )),
            )
            .child(
                Button::new("k5-restore", t(cx, k::RESTORE))
                    .small()
                    .text()
                    .disabled(
                        self.saving || self.creating || (!self.dirty() && self.error.is_none()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.restore(cx))),
            )
            .child(save);
        let entity = cx.entity();
        let level_on = self.draft.level;
        let level_switch = div()
            .id("k5-level")
            .role(gpui::Role::Group)
            .aria_label(t(cx, k::LEVEL))
            .flex()
            .items_center()
            .gap(px(rail.pad_x))
            .child(
                div()
                    .id("k5-toggle-level")
                    .debug_selector(|| "k5-toggle-level".into())
                    .role(gpui::Role::CheckBox)
                    .aria_label(t(cx, k::LEVEL))
                    .aria_toggled(if level_on {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .child(Switch::new("k5-switch-level", level_on).on_change(
                        move |value, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.draft.level = value;
                                cx.notify();
                            })
                        },
                    )),
            )
            .child(t(cx, k::LEVEL))
            .child(
                div()
                    .id("k5-level-hint")
                    .role(gpui::Role::Label)
                    .aria_label(t(cx, k::LEVEL_HINT))
                    .font_role(Role::Ui)
                    .type_px(theme.scale.caption, theme.scale.line_caption)
                    .text_color(p.muted().solid())
                    .child(t(cx, k::LEVEL_HINT)),
            );
        let entity = cx.entity();
        let linkable_on = self.draft.linkable;
        let linkable_switch = div()
            .id("k5-linkable")
            .role(gpui::Role::Group)
            .aria_label(t(cx, k::LINKABLE))
            .flex()
            .items_center()
            .gap(px(rail.pad_x))
            .child(
                div()
                    .id("k5-toggle-linkable")
                    .role(gpui::Role::CheckBox)
                    .aria_label(t(cx, k::LINKABLE))
                    .aria_toggled(if linkable_on {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .child(Switch::new("k5-switch-linkable", linkable_on).on_change(
                        move |value, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.draft.linkable = value;
                                cx.notify();
                            })
                        },
                    )),
            )
            .child(t(cx, k::LINKABLE));
        let has_color = self
            .draft
            .color
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty());
        let swatch_rgb = parsed_color.unwrap_or(p.accent);
        let color_pick_entity = cx.entity();
        let color_reset_entity = cx.entity();
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(page_space.card_gap + 2.0))
            .children(color.map(|color| {
                div()
                    .flex()
                    .gap(px(rail.pad_x))
                    .items_center()
                    .child(t(cx, k::COLOR))
                    .child(
                        ColorSwatch::new("k5-color-swatch", swatch_rgb)
                            .mark(mark)
                            .label(t(cx, common::CUSTOM_COLOR))
                            .on_pick(move |rgb, _, cx| {
                                let hex_value = color::hex(rgb);
                                color_pick_entity.update(cx, |this, cx| {
                                    this.draft.color = Some(hex_value.clone());
                                    if let Some(Input::Line(field, _)) =
                                        this.inputs.get(&Binding::Color)
                                    {
                                        field.update(cx, |f, cx| f.set_text(hex_value, cx));
                                    }
                                    cx.notify();
                                });
                            }),
                    )
                    .child(color)
                    .when(has_color, |row| {
                        row.child(
                            Button::new(
                                "k5-color-reset",
                                t(cx, keys::settings::appearance::ACCENT_RESET),
                            )
                            .text()
                            .small()
                            .on_click(move |_, _, cx| {
                                color_reset_entity.update(cx, |this, cx| {
                                    this.draft.color = None;
                                    if let Some(Input::Line(field, _)) =
                                        this.inputs.get(&Binding::Color)
                                    {
                                        field.update(cx, |f, cx| f.set_text("", cx));
                                    }
                                    cx.notify();
                                });
                            }),
                        )
                    })
            }))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(page_space.section_gap - 2.0))
                    .child(level_switch)
                    .child(self.accept_switch(&theme, cx)),
            )
            .children(
                self.draft
                    .settings
                    .accept
                    .unwrap_or(false)
                    .then(|| self.home_setting(&theme, cx)),
            )
            .when(!compact, |el| el.child(linkable_switch));
        content = content.child(SectionHeader::new(t(cx, k::MODULES)).structure());
        if compact {
            content = content.children(
                self.draft
                    .modules
                    .iter()
                    .map(|m| div().child(m.name.clone())),
            );
        } else {
            for module in self.draft.modules.clone() {
                content = content.child(self.module_row(&module, window, cx));
            }
            let owner = cx.entity_id();
            content = content.child(
                div()
                    .id("k5-module-end")
                    .min_h(px(36.0 - page_space.rail_row_less))
                    .on_drop(cx.listener(move |this, drag: &ModuleDrag, _, cx| {
                        if drag.owner == owner {
                            model::move_module(&mut this.draft, &drag.module, None);
                            cx.notify();
                        }
                    }))
                    .child(
                        Button::new("k5-add-module", t(cx, k::ADD_MODULE))
                            .small()
                            .text()
                            .icon(Icon::Plus)
                            .on_click(
                                cx.listener(|this, _, w, cx| this.show_picker(Picker::Add, w, cx)),
                            ),
                    ),
            );
        }
        // The settings for what lives below show while either switch is on
        // (both lists read them); their values stay when they are off.
        if self.draft.level || self.draft.settings.accept.unwrap_or(false) {
            content = content.child(self.level_settings(&theme, cx));
        }
        if !compact {
            if self.draft.level {
                content = content.child(self.actions(window, cx));
            }
            content = content.child(self.guidance(window, cx));
        }
        if let Some(conflict) = self.error {
            content = content.child(div().text_color(p.danger.solid()).child(t(
                cx,
                if conflict {
                    k::CONFLICT
                } else {
                    common::SAVE_FAILED
                },
            )));
        }
        let body = scroll_y("k5-body")
            .track_scroll(&self.scroll)
            .min_h_0()
            .flex_1()
            .child(content.pb(px(page_space.page_inset * 2.0)));
        let page = div()
            .id("k5-editor")
            .key_context("K5Template")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .px(px(if compact {
                rail.item_gap
            } else {
                page_space.page_inset + 8.0
            }))
            // Clear the title bar's band, where the Tab dock's marks and
            // pills sit over the paper (the material page does the same).
            .when(!compact, |el| {
                el.pt(px(dr_shell::workspace::TITLEBAR_HEIGHT))
            })
            .font_role(Role::Ui)
            .type_px(theme.scale.body, theme.scale.line_body)
            .text_color(p.ink(1).solid())
            .child(head)
            .child(body)
            .when(compact, |el| {
                el.child(
                    Button::new(
                        "v5-structure-full-template",
                        t(cx, keys::v5_fill::FULL_EDITOR),
                    )
                    .small()
                    .disabled(self.saving || self.draft.name.trim().is_empty())
                    .on_click(cx.listener(|this, _, window, cx| this.show_full_editor(window, cx))),
                )
            })
            .children(self.picker(window, cx))
            .children(self.mark_picker());
        if self.creating && !compact {
            let close = cx.entity_id();
            Dialog::new("k5-create", t(cx, k::NEW_TEMPLATE))
                .close_label(t(cx, common::CLOSE))
                .width(760.)
                .body(div().h(px(500.)).child(page))
                .on_close(move |_, cx| dr_shell::dialogs::hide(cx, close))
                .into_any_element()
        } else {
            page.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_shell::{Services, SettingsFile, ShellInfo};

    #[gpui::test]
    fn closing_a_new_full_template_pill_drops_its_blank_record_but_keeps_a_saved_edit(
        cx: &mut gpui::TestAppContext,
    ) {
        use std::time::{Duration, Instant};

        use dr_shell::actions::CloseActiveTab;

        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let book = seed.books[0].book_id().to_string();
        seed.write_to(&store).unwrap();
        let lib = dr_workspace::Workspace::open(store, Default::default()).unwrap();
        cx.update(|cx| {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(dr_ui::Appearance::Light),
                },
                Services {
                    library: Some(lib.clone()),
                    book: Some(book.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            );
            dr_shell::v3::set_custom_templates_enabled(true, cx);
            crate::init(cx);
        });
        let (shell, vcx) = cx.add_window_view(dr_shell::Workspace::new);
        vcx.simulate_resize(gpui::size(px(1280.), px(900.)));
        vcx.update(|window, _| window.activate_window());
        let wait = |vcx: &mut gpui::VisualTestContext,
                    stage: &str,
                    done: &mut dyn FnMut(&mut gpui::VisualTestContext) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                vcx.executor().advance_clock(Duration::from_millis(30));
                draw(vcx);
                if done(vcx) {
                    break;
                }
                assert!(Instant::now() < deadline, "{stage}");
                std::thread::sleep(Duration::from_millis(3));
            }
        };
        wait(vcx, "book did not open", &mut |vcx| {
            shell.read_with(vcx, |ws, _| ws.book.id == book && !ws.shelf_open)
        });
        let create = |vcx: &mut gpui::VisualTestContext| {
            vcx.update(|window, cx| {
                let host = PageViewHost {
                    workspace: shell.downgrade(),
                    library: lib.clone(),
                    book_id: book.clone(),
                    book: shell.read(cx).book.clone(),
                };
                dr_shell::v3::create_template(host, window, cx);
            });
            wait(vcx, "new template pill did not open", &mut |vcx| {
                shell.read_with(vcx, |ws, _| {
                    ws.nav
                        .current()
                        .is_some_and(|target| ws.module_page(target).is_some())
                })
            });
            shell.read_with(vcx, |ws, _| ws.nav.current().unwrap().clone())
        };
        let close = |vcx: &mut gpui::VisualTestContext| {
            vcx.update(|window, cx| window.dispatch_action(Box::new(CloseActiveTab), cx));
        };
        let stored = |id: &str| {
            Book::load(&lib, &book)
                .unwrap()
                .v3()
                .unwrap()
                .template(id)
                .cloned()
        };
        let journal = || lib.journal(Some("user"), 100).unwrap();

        let before = journal().len();
        let pristine = create(vcx);
        let Target::Template(pristine_id) = &pristine else {
            panic!("new pill must be an entry template");
        };
        assert!(stored(pristine_id.as_str()).is_some());
        close(vcx);
        wait(vcx, "pristine full template was not removed", &mut |vcx| {
            !shell.read_with(vcx, |ws, _| ws.nav.is_open(&pristine))
                && stored(pristine_id.as_str()).is_none()
        });
        assert_eq!(
            journal().len(),
            before,
            "creating and removing a blank is not an undo step"
        );
        let raw = lib.observe(&format!("book:{book}")).unwrap().value;
        assert!(
            raw["templates"].get(pristine_id.as_str()).is_none(),
            "no trash record"
        );

        let edited = create(vcx);
        let Target::Template(edited_id) = &edited else {
            panic!("new pill must be an entry template");
        };
        let editor = shell.read_with(vcx, |ws, _| {
            ws.module_page(&edited)
                .unwrap()
                .clone()
                .downcast::<TemplateEditor>()
                .unwrap()
        });
        editor.update(vcx, |editor, cx| {
            editor.draft.name = "Synthetic edited entry template".into();
            editor.save(cx);
        });
        // Close while the Save click's asynchronous write is still settling.
        close(vcx);
        wait(vcx, "saved template edit did not settle", &mut |vcx| {
            !shell.read_with(vcx, |ws, _| ws.nav.is_open(&edited))
                && !editor.read_with(vcx, |editor, _| editor.is_saving())
        });
        assert_eq!(
            stored(edited_id.as_str()).unwrap().name,
            "Synthetic edited entry template"
        );
        assert_eq!(journal().len(), before + 1);
    }

    #[gpui::test]
    fn snapshot_refresh_keeps_focused_input_and_refuses_a_concurrent_name(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let id = seed.books[0].book_id().to_string();
        seed.write_to(&store).unwrap();
        store.close().unwrap();
        let lib = dr_workspace::Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
        let book = Rc::new(Book::load(&lib, &id).unwrap());
        let original = book.v3().unwrap().template("tpl-chapter").unwrap().clone();
        cx.update(|cx| {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services {
                    library: Some(lib.clone()),
                    book: Some(id.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            )
        });
        let shell = cx.add_window(dr_shell::Workspace::new).root(cx).unwrap();
        let host = PageViewHost {
            workspace: shell.downgrade(),
            library: lib.clone(),
            book_id: id.clone(),
            book,
        };
        let (editor, cx) = cx.add_window_view(|window, cx| {
            TemplateEditor::new(host, Some(original.clone()), window, cx)
        });
        // An existing template's editor is a page, not in a dialog.
        editor.read_with(cx, |e, _| {
            assert!(!e.select("probe", Vec::new(), 0).is_in_dialog())
        });
        let field = editor.update_in(cx, |editor, window, cx| {
            let _ = editor.field(Binding::Name, "Synthetic name".into(), false, window, cx);
            let Input::Line(field, _) = &editor.inputs[&Binding::Name] else {
                unreachable!()
            };
            let field = field.clone();
            field.update(cx, |field, cx| field.set_text("Synthetic local draft", cx));
            window.focus(&field.focus_handle(cx), cx);
            editor.draft.name = "Synthetic local draft".into();
            field
        });
        let mut remote = original.clone();
        remote.mark = Some("future-mark".into());
        model::save(&lib, &id, Some(&original), &remote).unwrap();
        let changed = Rc::new(Book::load(&lib, &id).unwrap());
        editor.update_in(cx, |editor, window, cx| editor.follow(changed, window, cx));
        assert_eq!(
            field.read_with(cx, |field, _| field.text()),
            "Synthetic local draft"
        );
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.draft.name, "Synthetic local draft");
            assert_eq!(editor.draft.mark.as_deref(), Some("future-mark"));
            assert!(editor.error.is_none());
        });
        let mut renamed = remote.clone();
        renamed.name = "Synthetic remote name".into();
        model::save(&lib, &id, Some(&remote), &renamed).unwrap();
        let changed = Rc::new(Book::load(&lib, &id).unwrap());
        editor.update_in(cx, |editor, window, cx| editor.follow(changed, window, cx));
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.draft.name, "Synthetic local draft");
            assert_eq!(editor.error, Some(true));
            assert!(matches!(
                model::save(&lib, &id, editor.base.as_ref(), &editor.draft),
                Err(dr_workspace::WsError::Conflict(_))
            ));
        });
        editor.update(cx, |editor, cx| editor.restore(cx));
        editor.read_with(cx, |editor, _| {
            assert_eq!(editor.draft.name, renamed.name);
            assert!(!editor.dirty());
        });
        let other_id = lib
            .call(
                &dr_workspace::Actor::User,
                "project.create",
                serde_json::json!({
                    "name": "Synthetic other preview book"
                }),
            )
            .unwrap()["output"]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let other = Rc::new(Book::load(&lib, &other_id).unwrap());
        editor.update_in(cx, |editor, window, cx| {
            editor.draft.name = "Synthetic draft before switch".into();
            let request = editor.preview_request().unwrap();
            editor.preview_cache.start(request.clone());
            editor
                .preview_cache
                .publish(&request, Ok("Synthetic original projection".into()));
            editor.follow(other, window, cx);
            assert_eq!(editor.draft.name, "Synthetic draft before switch");
            assert_eq!(editor.base.as_ref().unwrap().name, renamed.name);
            assert!(editor.preview_request().is_none());
            assert!(editor.preview_cache.request.is_none());
            assert!(editor.preview_cache.text.is_none());
        });
        let own = Rc::new(Book::load(&lib, &id).unwrap());
        editor.update_in(cx, |editor, window, cx| {
            editor.follow(own, window, cx);
            assert_eq!(editor.preview_request().unwrap().book, id);
            assert_eq!(editor.draft.name, "Synthetic draft before switch");
        });
        // Guidance edits must not silently grant access or change context tiers.
        editor.update(cx, |editor, cx| {
            editor.draft.modules[0].agent = Some(ModuleAgentConfig {
                writable: false,
                read_tier: Some("on_demand".into()),
                instructions: "Synthetic existing guidance".into(),
            });
            Binding::AgentName.set(&mut editor.draft, "Synthetic \"helper\"".into());
            Binding::AgentDescription.set(&mut editor.draft, "Synthetic description".into());
            Binding::AgentInstructions
                .set(&mut editor.draft, "Synthetic author instructions".into());
            Binding::ModuleInstructions(editor.draft.modules[0].id.clone())
                .set(&mut editor.draft, "Synthetic module guidance".into());
            let module_agent = editor.draft.modules[0].agent.as_ref().unwrap();
            assert!(!module_agent.writable);
            assert_eq!(module_agent.read_tier.as_deref(), Some("on_demand"));
            let preview = crate::preview::project(&lib, &editor.preview_request().unwrap()).unwrap();
            assert_eq!(preview.template.agent.name, "Synthetic \"helper\"");
            assert_eq!(preview.template.agent.description, "Synthetic description");
            assert_eq!(preview.template.agent.instructions, "Synthetic author instructions");
            let projected_module = preview.template.modules.iter()
                .find(|module| module.id == editor.draft.modules[0].id).unwrap();
            assert_eq!(projected_module.agent.instructions, "Synthetic module guidance");
            assert!(!projected_module.agent.writable);
            assert_eq!(projected_module.agent.read_tier.as_deref(), Some("on_demand"));
            assert!(projected_module.capabilities.write_tools.is_empty());
            let encoded = serde_json::to_string(&preview).unwrap();
            assert_eq!(serde_json::from_str::<serde_json::Value>(&encoded).unwrap()
                ["template"]["agent"]["name"], "Synthetic \"helper\"");
            let saved = model::save(&lib, &id, editor.base.as_ref(), &editor.draft).unwrap();
            let book = Book::load(&lib, &id).unwrap();
            assert_eq!(book.v3().unwrap().template(&saved.id), Some(&saved));
            // No permission config existed on this new module: writing a note
            // must retain the model's default permission (true).
            let mut module = model::module("text", "Synthetic new field".into());
            let mid = module.id.clone();
            module.agent = None;
            editor.draft.modules.push(module);
            Binding::ModuleInstructions(mid).set(&mut editor.draft, "Synthetic note".into());
            assert!(
                editor
                    .draft
                    .modules
                    .last()
                    .unwrap()
                    .agent
                    .as_ref()
                    .unwrap()
                    .writable
            );
            let mut level = editor.host.book.v3().unwrap().template("tpl-storyline").unwrap().clone();
            level.settings.accept = Some(true);
            level.settings.display = Some("board".into());
            let request = crate::preview::Request { draft: level.clone(), ..editor.preview_request().unwrap() };
            let preview = crate::preview::project(&lib, &request).unwrap();
            assert_eq!(preview.level_defaults.as_ref().unwrap().accept, Some(true));
            assert_eq!(preview.level_defaults.as_ref().unwrap().display.as_deref(), Some("board"));
            let levels: Vec<_> = preview.structure.levels.iter()
                .filter(|entry| entry.template.as_deref() == Some(&level.id)).collect();
            assert!(!levels.is_empty());
            assert!(levels.iter().all(|entry| entry.effective_settings.values.accept));
            // A background completion can arrive after an input event but
            // before the next render has scheduled its replacement request.
            let captured = editor.preview_request().unwrap();
            editor.preview_open = true;
            editor.preview_cache.start(captured.clone());
            Binding::AgentInstructions.set(&mut editor.draft, "Synthetic just-typed text".into());
            assert!(!editor.finish_preview(&captured, Ok("stale text".into()), cx));
            assert!(editor.preview_cache.text.is_none());
            let current = editor.preview_request().unwrap();
            editor.preview_cache.start(current.clone());
            assert!(editor.finish_preview(&current, Ok("current text".into()), cx));
            assert_eq!(
                editor.draft.agent.as_ref().unwrap().instructions,
                "Synthetic just-typed text"
            );
            editor.preview_open = false;
            assert!(!editor.finish_preview(&current, Ok("closed preview".into()), cx));
        });
        editor.update_in(cx, |editor, window, cx| {
            let text = "Synthetic focused instructions\nH1 H2 H3";
            Binding::AgentInstructions.set(&mut editor.draft, text.into());
            let _ = editor.field(
                Binding::AgentInstructions,
                "Synthetic instructions".into(),
                true,
                window,
                cx,
            );
            let Input::Area(area, _) = &editor.inputs[&Binding::AgentInstructions] else {
                unreachable!()
            };
            let area = area.clone();
            area.update(cx, |area, cx| area.set_text(text, cx));
            window.focus(&area.focus_handle(cx), cx);
            editor.preview_open = true;
            let request = editor.preview_request().unwrap();
            editor.preview_cache.start(request.clone());
            assert!(editor.finish_preview(
                &request,
                Ok("Synthetic projected structure".into()),
                cx
            ));
            assert!(area.focus_handle(cx).is_focused(window));
            assert_eq!(area.read(cx).text(), text);
            assert_eq!(editor.draft.agent.as_ref().unwrap().instructions, text);
            editor.preview_open = false;
            editor.preview_task = None;
        });
    }

    #[gpui::test]
    fn unified_editor_switches_children_module_and_collapsed_level_settings(
        cx: &mut gpui::TestAppContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let id = seed.books[0].book_id().to_string();
        seed.write_to(&store).unwrap();
        store.close().unwrap();
        let lib = dr_workspace::Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
        let book = Rc::new(Book::load(&lib, &id).unwrap());
        cx.update(|cx| {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: None,
                },
                Services {
                    library: Some(lib.clone()),
                    book: Some(id.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            )
        });
        let shell = cx.add_window(dr_shell::Workspace::new).root(cx).unwrap();
        let host = PageViewHost {
            workspace: shell.downgrade(),
            library: lib.clone(),
            book_id: id.clone(),
            book,
        };
        let (editor, cx) =
            cx.add_window_view(|window, cx| TemplateEditor::new(host, None, window, cx));
        let (first_prose, children_id, second_prose) = editor.update(cx, |editor, cx| {
            assert!(editor.creating);
            assert!(!editor.draft.level);
            assert!(editor.draft.linkable);
            assert_eq!(editor.draft.modules.len(), 1);
            assert_eq!(editor.draft.modules[0].kind, "prose");
            assert!(editor.draft.modules[0].config.in_book);
            assert_eq!(editor.draft.settings.accept, None);

            let first_prose = editor.draft.modules[0].id.clone();
            let mut second = model::module("prose", "Synthetic notes prose".into());
            second.config.in_book = false;
            let second_prose = second.id.clone();
            model::add_module(&mut editor.draft, second);
            let children = model::module("children", "Synthetic below".into());
            let children_id = children.id.clone();
            model::add_module(&mut editor.draft, children);
            model::move_module(&mut editor.draft, &children_id, Some(&second_prose));

            editor.draft.level = true;
            editor.draft.settings.accept = Some(false);
            editor.draft.settings.display = Some("board".into());
            editor.draft.verbs.push(TemplateVerb {
                id: dr_model::id::new_uuid_v7(),
                name: "Synthetic child action".into(),
                description: String::new(),
                target_template: Some("tpl-chapter".into()),
                pos: Some("a0".into()),
            });
            cx.notify();
            (first_prose, children_id, second_prose)
        });
        cx.run_until_parked();
        editor.update(cx, |editor, cx| {
            let preview =
                crate::preview::project(&lib, &editor.preview_request().unwrap()).unwrap();
            assert!(preview.template.level);
            assert!(preview.template.linkable);
            assert_eq!(preview.book_prose_modules, vec![first_prose.clone()]);
            assert_eq!(preview.template.modules.len(), 3);
            assert_eq!(preview.template.modules[1].id, children_id);
            assert_eq!(preview.template.modules[1].kind, "children");
            assert_eq!(
                preview.template.modules[1].capabilities.read_tools,
                vec!["module.read", "entry.get"]
            );
            assert!(
                preview.template.modules[1]
                    .capabilities
                    .write_tools
                    .is_empty()
            );
            assert_eq!(preview.level_defaults.as_ref().unwrap().accept, Some(false));
            assert_eq!(preview.declared_actions.as_ref().unwrap().len(), 1);

            editor.reset_setting("accept");
            assert_eq!(editor.draft.settings.accept, None);
            editor.draft.settings.accept = Some(false);

            // Collapsing the default level switch hides level settings and actions
            // in the editor without erasing their stored values.
            editor.draft.level = false;
            editor.draft.linkable = false;
            cx.notify();
        });
        cx.run_until_parked();
        editor.read_with(cx, |editor, _| {
            let preview =
                crate::preview::project(&lib, &editor.preview_request().unwrap()).unwrap();
            assert!(!preview.template.level);
            assert!(!preview.template.linkable);
            assert!(preview.level_defaults.is_none());
            assert!(preview.declared_actions.is_none());

            let saved = model::save(&lib, &id, None, &editor.draft).unwrap();
            let loaded_book = Book::load(&lib, &id).unwrap();
            let persisted = loaded_book.v3().unwrap().template(&saved.id).unwrap();
            assert!(!persisted.level);
            assert!(!persisted.linkable);
            assert_eq!(persisted.settings.accept, Some(false));
            assert_eq!(persisted.settings.display.as_deref(), Some("board"));
            assert_eq!(persisted.verbs.len(), 1);
            assert_eq!(
                persisted
                    .modules
                    .iter()
                    .map(|m| m.id.as_str())
                    .collect::<Vec<_>>(),
                vec![
                    first_prose.as_str(),
                    children_id.as_str(),
                    second_prose.as_str()
                ]
            );
            assert!(persisted.modules[0].config.in_book);
            assert!(!persisted.modules[2].config.in_book);
        });
    }

    fn creating_editor(
        cx: &mut gpui::TestAppContext,
    ) -> (
        tempfile::TempDir,
        Entity<TemplateEditor>,
        &mut gpui::VisualTestContext,
    ) {
        cx.executor().allow_parking();
        let dir = tempfile::tempdir().unwrap();
        let store = dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev"))
            .unwrap();
        let seed = dr_testkit::seed::generate_v3(
            dr_testkit::seed::Preset::Tiny,
            dr_testkit::seed::DEFAULT_SEED,
        )
        .unwrap();
        let id = seed.books[0].book_id().to_string();
        seed.write_to(&store).unwrap();
        store.close().unwrap();
        let lib = dr_workspace::Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
        let book = Rc::new(Book::load(&lib, &id).unwrap());
        cx.update(|cx| {
            let _ = dr_ui::init(cx);
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "0.2.0-dev",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(dr_ui::Appearance::Light),
                },
                Services {
                    library: Some(lib.clone()),
                    book: Some(id.clone()),
                    ..Services::default()
                },
                SettingsFile::in_memory(),
                cx,
            )
        });
        let shell = cx.add_window(dr_shell::Workspace::new).root(cx).unwrap();
        let host = PageViewHost {
            workspace: shell.downgrade(),
            library: lib,
            book_id: id,
            book,
        };
        let (editor, cx) =
            cx.add_window_view(|window, cx| TemplateEditor::new(host, None, window, cx));
        cx.simulate_resize(gpui::size(px(1200.), px(900.)));
        draw(cx);
        (dir, editor, cx)
    }

    fn draw(cx: &mut gpui::VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, cx| {
                w.simulate_next_frame(cx);
                w.draw(cx).clear(cx);
            });
        }
    }

    /// Scrolls the editor's body until `id` sits near its top; its bounds.
    fn reveal(
        editor: &Entity<TemplateEditor>,
        cx: &mut gpui::VisualTestContext,
        id: &'static str,
    ) -> gpui::Bounds<gpui::Pixels> {
        let at = cx.debug_bounds(id).unwrap();
        let (viewport, offset) =
            editor.read_with(cx, |e, _| (e.scroll.bounds(), e.scroll.offset()));
        let shift = at.top() - viewport.top() - px(40.);
        editor.update(cx, |e, _| {
            e.scroll.set_offset(gpui::point(offset.x, offset.y - shift))
        });
        draw(cx);
        cx.debug_bounds(id).unwrap()
    }

    /// Opens 「添加模块」 where the pointer is, over the dialog's card.
    fn open_add_menu(editor: &Entity<TemplateEditor>, cx: &mut gpui::VisualTestContext) {
        cx.simulate_mouse_move(
            gpui::point(px(600.), px(450.)),
            None,
            gpui::Modifiers::default(),
        );
        editor.update_in(cx, |e, window, cx| e.show_picker(Picker::Add, window, cx));
        draw(cx);
    }

    #[gpui::test]
    fn the_add_module_menu_of_the_new_template_dialog_floats_above_it(
        cx: &mut gpui::TestAppContext,
    ) {
        let (_dir, editor, cx) = creating_editor(cx);
        open_add_menu(&editor, cx);
        let pick = cx.debug_bounds("k5-pick-kv").unwrap();
        cx.simulate_click(pick.center(), gpui::Modifiers::default());
        draw(cx);
        editor.read_with(cx, |e, _| {
            assert!(e.draft.modules.iter().any(|m| m.kind == "kv"));
            assert!(e.picker.is_none());
        });
        // 「下面的条目」 is offered until the template has it.
        open_add_menu(&editor, cx);
        let pick = cx.debug_bounds("k5-pick-children").unwrap();
        cx.simulate_click(pick.center(), gpui::Modifiers::default());
        draw(cx);
        open_add_menu(&editor, cx);
        assert!(cx.debug_bounds("k5-pick-kv").is_some());
        assert!(cx.debug_bounds("k5-pick-children").is_none());
        editor.read_with(cx, |e, _| {
            assert_eq!(
                e.draft
                    .modules
                    .iter()
                    .filter(|m| m.kind == "children")
                    .count(),
                1
            );
        });
    }

    #[gpui::test]
    fn the_level_selects_of_the_new_template_dialog_float_above_it(cx: &mut gpui::TestAppContext) {
        let (_dir, editor, cx) = creating_editor(cx);
        editor.update(cx, |e, cx| {
            e.draft.level = true;
            cx.notify();
        });
        draw(cx);
        let trigger = reveal(&editor, cx, "k5-display");
        cx.simulate_click(trigger.center(), gpui::Modifiers::default());
        draw(cx);
        // The fifth choice ("island") of the select's list (`<select>-choice-<n>`).
        let row = cx.debug_bounds("k5-display-choice-4").unwrap();
        cx.simulate_click(row.center(), gpui::Modifiers::default());
        draw(cx);
        editor.read_with(cx, |e, _| {
            assert_eq!(e.draft.settings.display.as_deref(), Some("island"));
            // Clicks reach a list painted under the dialog too (GPUI hit-tests
            // nested floats on top): what keeps it visible is its layer, see
            // dr-ui's `tests/layers.rs`.
            assert!(e.select("probe", Vec::new(), 0).is_in_dialog());
        });
    }
}
