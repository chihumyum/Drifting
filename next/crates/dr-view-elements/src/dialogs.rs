//! Canonical v3 level surface.
pub mod v3 {
    use dr_i18n::keys;
    use dr_shell::{actions::Dismiss, pages::PageViewHost, strings::t};
    use dr_ui::{
        components::{Button, Dialog, MenuItem, scroll_y},
        sand::Icon,
    };
    use gpui::{prelude::*, *};
    use serde_json::{Value, json};

    fn background_edit(
        lib: dr_workspace::Workspace,
        edit: crate::data::v3::Mutation,
        cx: &App,
    ) -> futures::channel::oneshot::Receiver<Result<Value, dr_workspace::WsError>> {
        let (tx, rx) = futures::channel::oneshot::channel();
        cx.background_executor()
            .spawn(async move {
                let _ = tx.send(edit.commit(&lib));
            })
            .detach();
        rx
    }
    struct Choice {
        label: SharedString,
        value: Value,
        checked: bool,
    }
    pub struct Picker {
        host: PageViewHost,
        level: String,
        key: &'static str,
        focus: FocusHandle,
        /// What had the keyboard when it opened.
        back: Option<FocusHandle>,
        busy: bool,
        error: bool,
        _workspace: Option<Subscription>,
    }
    pub fn open_setting(
        host: PageViewHost,
        level: String,
        key: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(host) = crate::data::v3::fresh(&host, cx) else {
            return;
        };
        if !host
            .book
            .v3()
            .is_some_and(|v| v.levels.contains_key(&level))
        {
            return;
        }
        let view = cx.new(|cx| Picker::new(host, level, key, cx));
        let back = window.focused(cx);
        view.update(cx, |view, _| view.back = back);
        window.focus(&view.read(cx).focus.clone(), cx);
        dr_shell::dialogs::show(cx, view.into());
    }
    pub fn restore(
        host: PageViewHost,
        level: String,
        key: &'static str,
        window: &mut Window,
        cx: &mut App,
    ) {
        if crate::data::v3::fresh(&host, cx).is_none() {
            return;
        }
        let book = host.book.clone();
        let view = cx.new(|cx| Picker::new(host, level, key, cx));
        let back = window.focused(cx);
        view.update(cx, |view, _| view.back = back);
        window.focus(&view.read(cx).focus.clone(), cx);
        dr_shell::dialogs::show(cx, view.clone().into());
        view.update(cx, |this, cx| this.apply(None, book, window, cx));
    }
    impl Picker {
        fn new(
            host: PageViewHost,
            level: String,
            key: &'static str,
            cx: &mut Context<Self>,
        ) -> Self {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |this, cx| this.follow(cx));
            })
            .detach();
            Self {
                host,
                level,
                key,
                focus: cx.focus_handle(),
                back: None,
                busy: false,
                error: false,
                _workspace: None,
            }
        }
        fn follow(&mut self, cx: &mut Context<Self>) {
            if let Some(ws) = self.host.workspace.upgrade() {
                self._workspace = Some(cx.observe(&ws, |this, ws, cx| {
                    let book = ws.read(cx).book.clone();
                    if book.id == this.host.book_id {
                        this.host.book = book;
                        cx.notify();
                    }
                }));
            }
        }
        fn close(&self, cx: &mut Context<Self>) {
            let id = cx.entity_id();
            dr_shell::dialogs::hide_to(cx, id, self.back.clone());
        }
        fn apply(
            &mut self,
            value: Option<Value>,
            book: std::rc::Rc<dr_shell::book::Book>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.busy {
                return;
            }
            if crate::data::v3::fresh(&self.host, cx).is_none() {
                self.close(cx);
                return;
            }
            let host = PageViewHost {
                book,
                ..self.host.clone()
            };
            if !host
                .book
                .v3()
                .is_some_and(|v| v.levels.contains_key(&self.level))
            {
                self.close(cx);
                return;
            }
            self.busy = true;
            self.error = false;
            let (id, key) = (self.level.clone(), self.key);
            let edit = match crate::data::v3::prepare_override(&host.book, &id, key, value) {
                Ok(edit) => edit,
                Err(error) => {
                    log::warn!("v3 level setting: {error}");
                    self.busy = false;
                    self.error = true;
                    cx.notify();
                    return;
                }
            };
            let lib = host.library;
            // Admit the write now; closing the window cannot cancel its database job.
            let job = background_edit(lib, edit, cx);
            cx.spawn_in(window, async move |this, cx| {
                let result = job.await.unwrap_or_else(|_| {
                    Err(dr_workspace::WsError::Internal(
                        "level write worker stopped".into(),
                    ))
                });
                let _ = this.update(cx, |this, cx| {
                    this.busy = false;
                    this.error = result.is_err();
                    if let Err(error) = &result {
                        log::warn!("v3 level setting: {error}");
                    }
                    if result.is_ok() {
                        this.close(cx);
                    } else {
                        cx.notify();
                    }
                });
            })
            .detach();
            cx.notify();
        }
        fn choices(&self, cx: &App) -> Vec<Choice> {
            let Some(v) = self.host.book.v3() else {
                return vec![];
            };
            let Some(l) = v.levels.get(&self.level) else {
                return vec![];
            };
            let s = &l.settings;
            let choice = |label: SharedString, value: Value, current: Value| Choice {
                label,
                checked: value == current,
                value,
            };
            match self.key {
                "display" => ["list", "grid", "board", "island"]
                    .into_iter()
                    .map(|value| {
                        choice(
                            dr_shell::v3::page::display_name(value, cx),
                            json!(value),
                            json!(s.display),
                        )
                    })
                    .collect(),
                "auto_link" | "accept" => {
                    let current = match self.key {
                        "auto_link" => s.auto_link,
                        _ => s.accept,
                    };
                    [true, false]
                        .into_iter()
                        .map(|value| {
                            choice(
                                t(
                                    cx,
                                    if value {
                                        keys::v3_levels::ON
                                    } else {
                                        keys::v3_levels::OFF
                                    },
                                ),
                                json!(value),
                                json!(current),
                            )
                        })
                        .collect()
                }
                "default_template" => std::iter::once(choice(
                    t(cx, keys::v3_levels::NONE),
                    Value::Null,
                    json!(s.default_template),
                ))
                .chain(
                    v.templates
                        .iter()
                        .filter(|t| t.deleted_at.is_none())
                        .map(|t| {
                            choice(
                                t.name.clone().into(),
                                json!(t.id),
                                json!(s.default_template),
                            )
                        }),
                )
                .collect(),
                "home" => std::iter::once(choice(
                    t(cx, keys::v3_levels::THIS_LEVEL),
                    Value::Null,
                    json!(s.home),
                ))
                .chain(
                    v.entries
                        .iter()
                        .filter(|e| e.id != self.level && v.levels.contains_key(&e.id))
                        .map(|e| choice(e.title.clone().into(), json!(e.id), json!(s.home))),
                )
                .collect(),
                "format_shortcuts" => [
                    ("full", keys::v3_levels::FORMAT_FULL),
                    ("notes", keys::v3_levels::FORMAT_NOTES),
                    ("plain", keys::v3_levels::FORMAT_PLAIN),
                ]
                .into_iter()
                .map(|(value, label)| choice(t(cx, label), json!(value), json!(s.format_shortcuts)))
                .collect(),
                _ => vec![],
            }
        }
    }
    impl Render for Picker {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let weak = cx.entity().downgrade();
            let close = weak.clone();
            let mut list = scroll_y("g2-setting-options")
                .max_h(px(360.0))
                .flex()
                .flex_col();
            for (index, choice) in self.choices(cx).into_iter().enumerate() {
                let weak = weak.clone();
                let value = choice.value;
                let book = self.host.book.clone();
                list = list.child(
                    MenuItem::new(
                        SharedString::from(format!("g2-setting-choice-{index}")),
                        Icon::Check,
                        choice.label,
                    )
                    .checked(choice.checked)
                    .disabled(self.busy)
                    .on_click(move |_, window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.apply(Some(value.clone()), book.clone(), window, cx)
                        });
                    }),
                );
            }
            if self.error {
                let error = t(cx, keys::common::SAVE_FAILED);
                list = list.child(
                    div()
                        .id("g2-setting-error")
                        .role(gpui::Role::Alert)
                        .aria_label(error.clone())
                        .child(error),
                );
            }
            let dialog = Dialog::new(
                "g2-setting-dialog",
                crate::category::v3::label(self.key, cx),
            )
            .width(420.0)
            .body(list)
            .action(
                Button::new("g2-setting-close", t(cx, keys::common::CLOSE))
                    .text()
                    .disabled(self.busy)
                    .on_click(move |_, _, cx| {
                        let _ = close.update(cx, |this, cx| this.close(cx));
                    }),
            )
            .on_close(move |_, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if !this.busy {
                        this.close(cx);
                    }
                });
            });
            div()
                .track_focus(&self.focus)
                .key_context("G2LevelPicker")
                .on_action(cx.listener(|this, _: &Dismiss, _, cx| {
                    if !this.busy {
                        this.close(cx);
                    }
                }))
                .child(dialog)
        }
    }
    #[derive(Clone, Copy)]
    pub enum EntryMode {
        Template,
        Membership,
        /// 「移动到…」: where the entry lives (2026-12-17).
        Move,
    }
    /// The picker's key context.
    pub const ENTRY_PICKER_KEYS: &str = "G2EntryPicker";
    gpui::actions!(
        entry_picker,
        [
            /// The place above the one the keyboard is on.
            SelectPrevious,
            /// The place below.
            SelectNext,
            /// Moves the entry to the place the keyboard is on.
            Confirm,
        ]
    );
    /// ↑↓ walk 「移动到…」's places, Enter moves there; the shell binds them
    /// (`keymap::add_bindings`).
    pub fn key_bindings() -> Vec<KeyBinding> {
        let c = Some(ENTRY_PICKER_KEYS);
        vec![
            KeyBinding::new("up", SelectPrevious, c),
            KeyBinding::new("down", SelectNext, c),
            KeyBinding::new("enter", Confirm, c),
        ]
    }
    pub struct EntryPicker {
        host: PageViewHost,
        origin: String,
        mode: EntryMode,
        focus: FocusHandle,
        /// What had the keyboard when it opened.
        back: Option<FocusHandle>,
        busy: bool,
        error: bool,
        /// The row the keyboard is on ([`Self::rows`]).
        at: Option<usize>,
        scroll: ScrollHandle,
        _workspace: Option<Subscription>,
    }
    pub fn open_entry(
        host: PageViewHost,
        origin: String,
        mode: EntryMode,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(host) = crate::data::v3::fresh(&host, cx) else {
            return;
        };
        if !host.book.v3().is_some_and(|v| v.entry(&origin).is_some()) {
            return;
        }
        let view = cx.new(|cx| EntryPicker::new(host, origin, mode, cx));
        let back = window.focused(cx);
        view.update(cx, |view, _| view.back = back);
        window.focus(&view.read(cx).focus.clone(), cx);
        dr_shell::dialogs::show(cx, view.into());
    }
    impl EntryPicker {
        fn new(
            host: PageViewHost,
            origin: String,
            mode: EntryMode,
            cx: &mut Context<Self>,
        ) -> Self {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |this, cx| this.follow(cx));
            })
            .detach();
            Self {
                host,
                origin,
                mode,
                focus: cx.focus_handle(),
                back: None,
                busy: false,
                error: false,
                at: None,
                scroll: Default::default(),
                _workspace: None,
            }
        }
        fn follow(&mut self, cx: &mut Context<Self>) {
            if let Some(ws) = self.host.workspace.upgrade() {
                self._workspace = Some(cx.observe(&ws, |this, ws, cx| {
                    let book = ws.read(cx).book.clone();
                    if book.id == this.host.book_id {
                        this.host.book = book;
                        cx.notify();
                    }
                }));
            }
        }
        fn close(&self, cx: &mut Context<Self>) {
            let id = cx.entity_id();
            dr_shell::dialogs::hide_to(cx, id, self.back.clone());
        }
        /// The places 「移动到…」 offers, each with whether the entry lives
        /// there now.
        fn places(&self) -> Vec<(Option<String>, bool)> {
            let book = &self.host.book;
            let here = crate::data::v3::residence(book, &self.origin);
            crate::data::v3::move_targets(book, &self.origin)
                .into_iter()
                .map(|place| {
                    let current = here.as_ref() == Some(&place);
                    (place, current)
                })
                .collect()
        }
        /// The rows of the list, each with whether it is as it would make
        /// things (and has nothing to do).
        fn rows(&self) -> Vec<bool> {
            let book = &self.host.book;
            match self.mode {
                EntryMode::Move => self.places().iter().map(|(_, current)| *current).collect(),
                EntryMode::Membership => crate::data::v3::membership_hosts(book, &self.origin)
                    .iter()
                    .map(|_| false)
                    .collect(),
                EntryMode::Template => {
                    let entry = book.v3().and_then(|v| v.entry(&self.origin));
                    let now = entry.and_then(|entry| entry.template.as_ref());
                    crate::data::v3::switch_templates(book, &self.origin)
                        .iter()
                        .map(|id| now == Some(id))
                        .collect()
                }
            }
        }
        /// The keyboard onto the next row that does something, `step` on.
        fn step(&mut self, step: isize, cx: &mut Context<Self>) {
            let rows = self.rows();
            let open: Vec<usize> = (0..rows.len()).filter(|&i| !rows[i]).collect();
            if open.is_empty() {
                return;
            }
            let at = match self.at.and_then(|at| open.iter().position(|&i| i == at)) {
                Some(k) => (k as isize + step).rem_euclid(open.len() as isize) as usize,
                None if step < 0 => open.len() - 1,
                None => 0,
            };
            self.at = Some(open[at]);
            self.scroll.scroll_to_item(open[at]);
            cx.notify();
        }
        fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let Some(at) = self.at else { return };
            if self.rows().get(at) != Some(&false) {
                return;
            }
            let book = self.host.book.clone();
            let (hosts, templates) = (
                crate::data::v3::membership_hosts,
                crate::data::v3::switch_templates,
            );
            match self.mode {
                EntryMode::Move => {
                    if let Some((place, _)) = self.places().into_iter().nth(at) {
                        self.move_to(place, book, window, cx);
                    }
                }
                EntryMode::Membership => {
                    if let Some(host) = hosts(&book, &self.origin).get(at) {
                        self.membership(host, false, book, window, cx);
                    }
                }
                EntryMode::Template => {
                    if let Some(template) = templates(&book, &self.origin).get(at) {
                        self.change_template(template, book, window, cx);
                    }
                }
            }
        }
        fn move_to(
            &mut self,
            parent: Option<String>,
            book: std::rc::Rc<dr_shell::book::Book>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.busy {
                return;
            }
            let Some(host) = self.host(book, cx) else {
                self.close(cx);
                return;
            };
            if !crate::data::v3::move_targets(&host.book, &self.origin).contains(&parent)
                || crate::data::v3::residence(&host.book, &self.origin) == Some(parent.clone())
            {
                return;
            }
            let input = json!({"book":host.book_id,"id":self.origin,"parent":parent});
            self.submit(host, "entry.move", input, true, window, cx);
        }
        fn host(&self, book: std::rc::Rc<dr_shell::book::Book>, cx: &App) -> Option<PageViewHost> {
            let current = crate::data::v3::fresh(&self.host, cx)?;
            current.book.v3()?.entry(&self.origin)?;
            Some(PageViewHost {
                book,
                ..self.host.clone()
            })
        }
        fn change_template(
            &mut self,
            template: &str,
            book: std::rc::Rc<dr_shell::book::Book>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.busy {
                return;
            }
            let Some(host) = self.host(book, cx) else {
                self.close(cx);
                return;
            };
            if !crate::data::v3::switch_templates(&host.book, &self.origin)
                .iter()
                .any(|id| id == template)
            {
                return;
            }
            let input = json!({"book":host.book_id,"id":self.origin,"template":template});
            self.submit(host, "entry.update", input, true, window, cx);
        }
        fn membership(
            &mut self,
            host_id: &str,
            primary: bool,
            book: std::rc::Rc<dr_shell::book::Book>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.busy {
                return;
            }
            let Some(host) = self.host(book, cx) else {
                self.close(cx);
                return;
            };
            let Some(v) = host.book.v3() else { return };
            if !crate::data::v3::membership_hosts(&host.book, &self.origin)
                .iter()
                .any(|id| id == host_id)
            {
                return;
            }
            let contains = v
                .memberships
                .iter()
                .any(|m| m.host == host_id && m.member == self.origin);
            let name = if primary {
                "membership.primary"
            } else if contains {
                "membership.remove"
            } else {
                "membership.add"
            };
            let primary_host =
                if v.entry(&self.origin).and_then(|e| e.primary.as_deref()) == Some(host_id) {
                    None
                } else {
                    Some(host_id)
                };
            let input = if primary {
                json!({"book":host.book_id,"member":self.origin,"host":primary_host})
            } else {
                json!({"book":host.book_id,"member":self.origin,"host":host_id})
            };
            self.submit(host, name, input, false, window, cx);
        }
        fn submit(
            &mut self,
            host: PageViewHost,
            name: &'static str,
            input: Value,
            close: bool,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let edit = match crate::data::v3::prepare(&host.book, name, input) {
                Ok(edit) => edit,
                Err(error) => {
                    log::warn!("v3 entry selector: {error}");
                    self.error = true;
                    cx.notify();
                    return;
                }
            };
            self.busy = true;
            self.error = false;
            cx.notify();
            // Changing the template offers 「撤销」 once it is done (a move
            // is offered by the workspace's notice for every move,
            // `undo::is_offered_move`).
            let offer = (name == "entry.update").then(|| host.clone());
            let origin = self.origin.clone();
            let lib = host.library;
            let (tx, job) = futures::channel::oneshot::channel();
            cx.background_executor()
                .spawn(async move {
                    let _ = tx.send(edit.commit_answer(&lib));
                })
                .detach();
            cx.spawn_in(window, async move |this, cx| {
                let answer = job.await.unwrap_or_else(|_| {
                    Err(dr_workspace::WsError::Internal(
                        "entry write worker stopped".into(),
                    ))
                });
                let _ = this.update(cx, |this, cx| {
                    if let (Some(host), Ok(answer)) = (&offer, &answer) {
                        let label = t(cx, keys::v3_shell::CHANGE_TEMPLATE);
                        dr_shell::workspace::toast::offer_undo_after(
                            host, label, &origin, answer, cx,
                        );
                    }
                    this.busy = false;
                    this.error = answer.is_err();
                    match answer {
                        Ok(_) if close => this.close(cx),
                        Ok(_) => {}
                        Err(error) => log::warn!("v3 entry selector: {error}"),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
    impl Render for EntryPicker {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let book = self.host.book.clone();
            let Some(v) = book.v3() else {
                return div().into_any_element();
            };
            let Some(entry) = v.entry(&self.origin) else {
                return div().into_any_element();
            };
            let weak = cx.entity().downgrade();
            let title = t(
                cx,
                match self.mode {
                    EntryMode::Template => keys::v3_shell::CHANGE_TEMPLATE,
                    EntryMode::Membership => keys::v3_shell::BELONG_TO,
                    EntryMode::Move => keys::v3_shell::MOVE_TO_TITLE,
                },
            );
            let mut body = div()
                .id("g2-entry-options")
                .role(gpui::Role::Group)
                .aria_label(title.clone())
                .flex()
                .flex_col()
                .gap(px(8.0));
            let mut list = scroll_y("g2-entry-choices")
                .max_h(px(320.0))
                .track_scroll(&self.scroll)
                .flex()
                .flex_col();
            if matches!(self.mode, EntryMode::Move) {
                // Each place under the titles of the places it is in.
                let mut above: std::collections::HashMap<&str, &str> = Default::default();
                for (level, l) in &v.levels {
                    for child in &l.children {
                        above.insert(child.as_str(), level.as_str());
                    }
                }
                let path = |id: &str| -> String {
                    let mut titles = Vec::new();
                    let mut at = above.get(id).copied();
                    while let Some(level) = at {
                        titles.push(v.entry(level).map_or("", |e| e.title.as_str()));
                        at = above.get(level).copied();
                    }
                    titles.reverse();
                    titles.join(" / ")
                };
                for (index, (place, current)) in self.places().into_iter().enumerate() {
                    let (icon, label, trailing) = match place.as_deref() {
                        None => (
                            dr_ui::components::menu::RowIcon::Brush(Icon::Folder),
                            t(cx, keys::v3_shell::OUTERMOST),
                            String::new(),
                        ),
                        Some(id) => {
                            let Some(target) = dr_shell::v3::entry_target(id) else {
                                continue;
                            };
                            let (mark, color) = book.mark(&target);
                            let title = book.title(&target).unwrap_or_default().to_owned();
                            (
                                dr_ui::components::menu::RowIcon::Mark(mark, color),
                                title.into(),
                                path(id),
                            )
                        }
                    };
                    let go = weak.clone();
                    let chosen = place.clone();
                    let selected_book = book.clone();
                    let mut item = MenuItem::new(
                        SharedString::from(format!(
                            "g2-move-{}",
                            place.as_deref().unwrap_or("outermost")
                        )),
                        icon,
                        label,
                    )
                    .checked(current)
                    .current(self.at == Some(index))
                    .disabled(self.busy || current)
                    .on_click(move |_, window, cx| {
                        let _ = go.update(cx, |this, cx| {
                            this.move_to(chosen.clone(), selected_book.clone(), window, cx);
                        });
                    });
                    if !trailing.is_empty() {
                        item = item.trailing(trailing);
                    }
                    list = list.child(item);
                }
            } else if matches!(self.mode, EntryMode::Membership) {
                let hosts = crate::data::v3::membership_hosts(&book, &self.origin);
                for (index, id) in hosts.into_iter().enumerate() {
                    let Some(host) = v.entry(&id) else { continue };
                    let Some(target) = dr_shell::v3::entry_target(&id) else {
                        continue;
                    };
                    let (mark, color) = book.mark(&target);
                    let contains = v
                        .memberships
                        .iter()
                        .any(|m| m.host == id && m.member == self.origin);
                    let select = weak.clone();
                    let host_id = id.clone();
                    let primary = weak.clone();
                    let primary_id = id.clone();
                    let selected_book = book.clone();
                    let primary_book = book.clone();
                    let mut row = div()
                        .id(SharedString::from(format!("g2-membership-row-{id}")))
                        .role(gpui::Role::Group)
                        .aria_label(host.title.clone())
                        .flex()
                        .items_center()
                        .min_w_0()
                        .child(
                            div().flex_1().min_w_0().child(
                                MenuItem::new(
                                    SharedString::from(format!("g2-membership-{id}")),
                                    dr_ui::components::menu::RowIcon::Mark(mark, color),
                                    host.title.clone(),
                                )
                                .checked(contains)
                                .current(self.at == Some(index))
                                .disabled(self.busy)
                                .on_click(move |_, window, cx| {
                                    let _ = select.update(cx, |this, cx| {
                                        this.membership(
                                            &host_id,
                                            false,
                                            selected_book.clone(),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                            ),
                        );
                    if contains {
                        row = row.child(
                            Button::new(
                                SharedString::from(format!("g2-primary-{id}")),
                                t(cx, keys::v3_levels::PRIMARY),
                            )
                            .small()
                            .when(entry.primary.as_deref() == Some(id.as_str()), |button| {
                                button.primary()
                            })
                            .when(entry.primary.as_deref() != Some(id.as_str()), |button| {
                                button.text()
                            })
                            .disabled(self.busy)
                            .on_click(move |_, window, cx| {
                                let _ = primary.update(cx, |this, cx| {
                                    this.membership(
                                        &primary_id,
                                        true,
                                        primary_book.clone(),
                                        window,
                                        cx,
                                    )
                                });
                            }),
                        );
                    }
                    list = list.child(row);
                }
            } else {
                let templates = crate::data::v3::switch_templates(&book, &self.origin);
                for (index, id) in templates.into_iter().enumerate() {
                    let Some(template) = v.template(&id) else {
                        continue;
                    };
                    let Ok(template_id) = id.parse() else {
                        continue;
                    };
                    let (mark, color) = book.mark(&dr_shell::nav::Target::Template(template_id));
                    let change = weak.clone();
                    let selected_book = book.clone();
                    let checked = entry.template.as_ref() == Some(&id);
                    list = list.child(
                        MenuItem::new(
                            SharedString::from(format!("g2-template-choice-{id}")),
                            dr_ui::components::menu::RowIcon::Mark(mark, color),
                            template.name.clone(),
                        )
                        .checked(checked)
                        .current(self.at == Some(index))
                        .disabled(self.busy || checked)
                        .on_click(move |_, window, cx| {
                            let _ = change.update(cx, |this, cx| {
                                this.change_template(&id, selected_book.clone(), window, cx);
                            });
                        }),
                    );
                }
            }
            body = body.child(list);
            if self.error {
                let error = t(cx, keys::common::SAVE_FAILED);
                body = body.child(
                    div()
                        .id("g2-entry-error")
                        .role(gpui::Role::Alert)
                        .aria_label(error.clone())
                        .child(error),
                );
            }
            let cancel = weak.clone();
            let close = weak.clone();
            let dialog = Dialog::new("g2-entry-dialog", title.clone())
                .width(420.0)
                .body(body)
                .action(
                    Button::new("g2-entry-cancel", t(cx, keys::common::CLOSE))
                        .text()
                        .disabled(self.busy)
                        .on_click(move |_, _, cx| {
                            let _ = cancel.update(cx, |this, cx| this.close(cx));
                        }),
                )
                .on_close(move |_, cx| {
                    let _ = close.update(cx, |this, cx| {
                        if !this.busy {
                            this.close(cx);
                        }
                    });
                });
            div()
                .id("g2-entry-picker")
                .track_focus(&self.focus)
                .key_context(ENTRY_PICKER_KEYS)
                .on_action(cx.listener(|this, _: &Dismiss, _, cx| {
                    if !this.busy {
                        this.close(cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.step(-1, cx)))
                .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.step(1, cx)))
                .on_action(cx.listener(|this, _: &Confirm, window, cx| this.confirm(window, cx)))
                .child(dialog)
                .into_any_element()
        }
    }
}
