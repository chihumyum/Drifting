//! The assist under a finger (docs/rust-rewrite/phone.md).
//!
//! - A tap on a linked name opens what it links to, as a click does on the
//!   desktop, whether the text is read or written; it is only read
//!   afterwards. A name held opens its card at the window's foot: what it
//!   is, and 打开, 批注, 交给 Agent.
//! - A finger held on the text selects the sentence
//!   ([`gpui_prose::input::touch`]).
//! - The selection bar does not float: the shell's row over the keyboard
//!   draws its buttons ([`Assist::keys`], [`Assist::format_keys`]), for a
//!   comment being written as for a page's text ([`comment_written`]).
//! - Where the system has a menu for text ([`dr_ui::text_menu`]) the words
//!   selected get it as the finger lifts: 拷贝, 粘贴, 批注, 交给 Agent. A tap
//!   where the caret already stands gets 粘贴 and 全选.

use std::rc::Rc;

use dr_ui::fonts::Role;
use dr_ui::sand::{self, Icon, KindMark};
use dr_ui::style::DrStyled as _;
use dr_ui::text_menu::{self, Edit, Item, Menu};
use dr_ui::theme::Theme;
use dr_ui::tokens::surface;
use dr_ui::touch;
use gpui::{
    AnyElement, App, Context, DispatchPhase, Entity, Global, HitboxBehavior,
    InteractiveElement as _, IntoElement, LongPressEvent, MouseDownEvent, ObjectFit,
    ParentElement as _, Pixels, Point, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, TouchPhase, WeakEntity, Window, canvas, div, img,
    prelude::FluentBuilder as _, px,
};
use gpui_prose::input::actions;
use gpui_prose::schema::block;
use gpui_prose::text::{BlockKind, ORIGIN_USER};
use gpui_prose::{HostStep, ProseEditor};
use loro::LoroValue;

use super::{Assist, AssistProfile, BlockChoice, NoteChoice, OpenCard};

/// What an item of the system's menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Taken {
    Cut,
    Copy,
    Paste,
    SelectAll,
    Comment,
    Agent,
}

/// What only the phone keeps.
#[derive(Default)]
pub(super) struct PhoneState {
    /// A held finger is choosing words.
    holding: bool,
    /// The row's buttons are the formats.
    formats: bool,
    /// What the row showed last: it is drawn again when that changes.
    shown: Option<(Keys, Vec<bool>)>,
}

/// What the row over the keyboard is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// The caret is in the text.
    Writing,
    /// Words are selected.
    Selected,
    /// The formats, for the caret's paragraph or the words selected.
    Formats,
}

/// A format of the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Block(BlockChoice),
    Mark(&'static str),
    List,
}

impl Format {
    /// What its button is called where nobody reads it.
    pub fn name(self) -> &'static str {
        match self {
            Format::Mark(key) => key,
            Format::Block(BlockChoice::Body) => "body",
            Format::Block(BlockChoice::H1) => "h1",
            Format::Block(BlockChoice::H2) => "h2",
            Format::Block(BlockChoice::H3) => "h3",
            Format::Block(BlockChoice::Quote) => "quote",
            Format::Block(BlockChoice::Rule) => "rule",
            Format::List => "list",
        }
    }
}

/// One of the row's formats, as it is where the author is.
#[derive(Clone, Debug)]
pub struct FormatKey {
    pub format: Format,
    pub icon: Icon,
    pub label: SharedString,
    pub on: bool,
}

type Comment = Rc<dyn Fn(&str, &mut Window, &mut App)>;
type HandOver = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// What a name's card and the system's menu ask of the shell.
struct Host {
    comment: Comment,
    agent: HandOver,
}

impl Global for Host {}

/// Registers what a name's card does besides opening it: a comment on the
/// entry, and its name handed to the Agent.
pub fn set_host(
    cx: &mut App,
    comment: impl Fn(&str, &mut Window, &mut App) + 'static,
    agent: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    cx.set_global(Host {
        comment: Rc::new(comment),
        agent: Rc::new(agent),
    });
}

/// The comments open to be written in, wherever they are drawn.
#[derive(Default)]
struct Comments(Vec<WeakEntity<Assist>>);

impl Global for Comments {}

/// Notes that `cx`'s assist is a comment's.
pub(super) fn is_a_comment(cx: &mut Context<Assist>) {
    let this = cx.weak_entity();
    let comments = &mut cx.default_global::<Comments>().0;
    comments.retain(|comment| comment.upgrade().is_some());
    comments.push(this);
}

/// The comment that has the keyboard in `window`, if one has: the row over
/// it is drawn for this one, whichever panel or card it is in.
pub fn comment_written(window: &Window, cx: &App) -> Option<Entity<Assist>> {
    let comments = &cx.try_global::<Comments>()?.0;
    comments
        .iter()
        .filter_map(WeakEntity::upgrade)
        .find(|assist| assist.read(cx).writes(window, cx))
}

impl Assist {
    pub fn prose(&self) -> &Entity<ProseEditor> {
        &self.editor
    }

    /// Whether the text has the keyboard.
    pub fn writes(&self, window: &Window, cx: &App) -> bool {
        gpui::Focusable::focus_handle(self.editor.read(cx), cx).is_focused(window)
    }

    /// What the row over the keyboard is for now; `None` when the text has
    /// neither the caret nor a held selection.
    pub fn keys(&self, window: &Window, cx: &App) -> Option<Keys> {
        let e = self.editor.read(cx);
        if !self.writes(window, cx) && !e.holds_selection() {
            None
        } else if self.phone.formats {
            Some(Keys::Formats)
        } else if e.selection().is_empty() {
            Some(Keys::Writing)
        } else {
            Some(Keys::Selected)
        }
    }

    /// Whether the text holds a selection without the keyboard.
    pub fn holds_selection(&self, cx: &App) -> bool {
        self.editor.read(cx).holds_selection()
    }

    /// Shows the row's formats, or goes back.
    pub fn show_formats(&mut self, on: bool, cx: &mut Context<Self>) {
        self.phone.formats = on;
        cx.notify();
    }

    /// The row's formats, in its order: the marks the desktop's bar has, then
    /// what a whole paragraph can be. A comment has no headings.
    pub fn format_keys(&self, cx: &mut Context<Self>) -> Vec<FormatKey> {
        let (marks, blocks) = self.active_formats(cx);
        let strings = crate::file_host::strings(cx);
        let mut keys: Vec<FormatKey> = super::marks(&strings)
            .into_iter()
            .zip(marks)
            .map(|((key, icon, label), on)| FormatKey {
                format: Format::Mark(key),
                icon,
                label,
                on,
            })
            .collect();
        let block = |choice: BlockChoice, on: bool| FormatKey {
            format: Format::Block(choice),
            icon: choice.icon(),
            label: self.block_label(choice),
            on,
        };
        if self.profile == AssistProfile::Full {
            keys.extend([
                block(BlockChoice::H1, blocks.h1),
                block(BlockChoice::H2, blocks.h2),
                block(BlockChoice::H3, blocks.h3),
            ]);
        }
        keys.extend([
            block(BlockChoice::Quote, blocks.quote),
            FormatKey {
                format: Format::List,
                icon: NoteChoice::Bullet.icon(),
                label: strings.slash_bullet_list,
                on: blocks.list,
            },
        ]);
        keys
    }

    /// Puts `format` on the selected words (or the caret's paragraph), or
    /// takes it off where they have it. The words stay selected.
    pub fn apply_format(&mut self, format: Format, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.editor.read(cx).holds_selection();
        let on = self
            .format_keys(cx)
            .iter()
            .any(|key| key.format == format && key.on);
        match format {
            Format::Mark(key) => self.bar_mark(key, window, cx),
            Format::Block(BlockChoice::Quote) => {
                self.take_bar(cx);
                self.bar_block(BlockChoice::Quote, window, cx);
            }
            Format::Block(choice) => {
                let kind = match choice {
                    _ if on => BlockKind::Body,
                    BlockChoice::H1 => BlockKind::H1,
                    BlockChoice::H2 => BlockKind::H2,
                    BlockChoice::H3 => BlockKind::H3,
                    _ => BlockKind::Body,
                };
                self.editor
                    .update(cx, |e, cx| e.set_paragraphs(kind, window, cx));
            }
            Format::List => {
                let sel = self.editor.read(cx).selection();
                if sel.spans_chapters() {
                    return;
                }
                let range = sel.range();
                self.write(sel.chapter, HostStep::Own, window, cx, move |doc| {
                    for ix in doc.line_of(range.start)..=doc.line_of(range.end) {
                        let list = (!on).then(|| LoroValue::from("bullet"));
                        doc.set_block_attr(ix, block::LIST, list, ORIGIN_USER);
                        if on {
                            doc.set_block_attr(ix, block::LIST_LEVEL, None, ORIGIN_USER);
                        }
                    }
                    None
                });
            }
        }
        if held {
            self.editor.update(cx, |e, _| e.keep_held());
        }
        self.phone_changed(window, cx);
    }

    /// Copies the selected words (with their format, as the copy command)
    /// and lets them go.
    pub fn copy_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        let copied = crate::clipboard::copy_selected(&editor, false, window, cx);
        editor.update(cx, |e, cx| {
            if !copied {
                e.copy_selection(window, cx);
            }
            e.drop_selection(cx);
        });
    }

    /// Asks for a comment on the selected words; whether there were any.
    pub fn comment_selection(&mut self, cx: &mut Context<Self>) -> bool {
        self.take_bar(cx);
        let words = !self.bar_across && self.selected_words(cx).is_some();
        if words {
            self.bar_comment(cx);
        }
        words
    }

    pub fn selected_words(&self, cx: &App) -> Option<String> {
        let words = self.editor.read(cx).selected_text();
        (!words.trim().is_empty()).then(|| words.trim().to_owned())
    }

    /// The entry the caret is in.
    pub fn entry(&self, cx: &App) -> Option<String> {
        let chapter = self.editor.read(cx).selection().chapter;
        self.own_id(chapter).map(str::to_owned)
    }

    /// The selection is what the bar's commands are for, settled or not.
    fn take_bar(&mut self, cx: &App) {
        let sel = self.editor.read(cx).selection();
        self.bar = Some((sel.chapter, sel.range()));
        self.bar_across = sel.spans_chapters();
    }

    /// The row is drawn again when what it shows changes.
    pub(super) fn phone_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !touch::is_phone(cx) {
            return;
        }
        let keys = self.keys(window, cx);
        if keys.is_none() {
            self.phone.formats = false;
        }
        let shown = keys.map(|keys| {
            let on = match keys {
                Keys::Formats => self.format_keys(cx).iter().map(|key| key.on).collect(),
                _ => Vec::new(),
            };
            (keys, on)
        });
        if shown != self.phone.shown {
            self.phone.shown = shown;
            window.refresh();
        }
    }

    // ----- the system's menu ------------------------------------------------------------

    /// Asks the system for its menu over the selected words, or the caret.
    pub(super) fn offer_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !text_menu::has(cx) || !touch::is_phone(cx) {
            return;
        }
        let e = self.editor.read(cx);
        let Some(over) = e.selection_place(window) else {
            return;
        };
        let strings = crate::file_host::strings(cx);
        let caret = e.selection().is_empty();
        let (items, takes): (Vec<Item>, Vec<Taken>) = if caret {
            let doc = e.book().chapters.get(e.selection().chapter);
            let empty = doc.is_none_or(|chapter| chapter.doc.max_cursor() == 0);
            let mut all = vec![(Item::Edit(Edit::Paste), Taken::Paste)];
            if !empty {
                all.push((Item::Edit(Edit::SelectAll), Taken::SelectAll));
            }
            all
        } else if self.profile == AssistProfile::Comment {
            // A comment being written, or a cell: a field like any other.
            vec![
                (Item::Edit(Edit::Cut), Taken::Cut),
                (Item::Edit(Edit::Copy), Taken::Copy),
                (Item::Edit(Edit::Paste), Taken::Paste),
            ]
        } else {
            vec![
                (Item::Edit(Edit::Copy), Taken::Copy),
                (Item::Edit(Edit::Paste), Taken::Paste),
                (Item::Own(strings.slash_comment), Taken::Comment),
                (Item::Own(strings.hand_to_agent), Taken::Agent),
            ]
        }
        .into_iter()
        .unzip();
        let this = cx.weak_entity();
        let take = Rc::new(move |ix: usize, window: &mut Window, cx: &mut App| {
            if let (Some(&taken), Some(this)) = (takes.get(ix), this.upgrade()) {
                take_item(&this, taken, window, cx);
            }
        });
        text_menu::show(Menu { items, over, take }, window, cx);
    }

    /// 交给 Agent: the selected words quoted in its composer; they are let
    /// go, and the text is only read again.
    fn hand_over_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(words) = self.selected_words(cx) else {
            return;
        };
        let Some(agent) = cx.try_global::<Host>().map(|host| host.agent.clone()) else {
            return;
        };
        self.editor.update(cx, |e, cx| e.drop_selection(cx));
        window.blur(cx);
        window.dismiss_virtual_keyboard();
        window.defer(cx, move |window, cx| agent(words, window, cx));
    }

    /// A tap that is for the menu: on the words selected, or where the caret
    /// stands with the keyboard up. The one that puts the menu away does no
    /// more than that.
    fn menu_tap(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !text_menu::has(cx) || self.menu.is_some() || self.card.is_some() {
            return false;
        }
        if event.click_count > 1 {
            // The text selects a word first.
            cx.defer_in(window, |a, window, cx| {
                if !a.editor.read(cx).selection().is_empty() {
                    a.offer_menu(window, cx);
                }
            });
            return false;
        }
        let e = self.editor.read(cx);
        let writing = gpui::Focusable::focus_handle(e, cx).is_focused(window);
        let sel = e.selection();
        let ours = if e.composition().is_some() {
            false
        } else if sel.is_empty() {
            let caret = sel.start();
            writing && self.editor.update(cx, |e, _| e.text_at(event.position)) == Some(caret)
        } else {
            (writing || e.holds_selection()) && e.is_selected_at(event.position)
        };
        if ours && !text_menu::up(cx) {
            self.offer_menu(window, cx);
        }
        ours
    }

    // ----- a finger ------------------------------------------------------------------

    /// The link painted at a window position.
    fn link_under(&self, at: Point<Pixels>, cx: &App) -> Option<(usize, SharedString)> {
        if self.relate.composing() || !self.entity_link_interactive {
            return None;
        }
        let (chapter, id) = self
            .editor
            .read(cx)
            .painted_group("links")
            .into_iter()
            .find(|link| link.boxes.iter().any(|b| b.contains(&at)))
            .map(|link| (link.chapter, link.key.id.clone()))?;
        self.link_target(chapter, &id, cx)?;
        Some((chapter, id))
    }

    /// Opens what the link painted as `id` goes to; whether it did. The
    /// text left behind is only read, and so is the page that opens.
    fn go_to_link(
        &mut self,
        chapter: usize,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(link) = self.painted_link(chapter, id, cx) else {
            return false;
        };
        let opened = self.open_entity_link_v3(link, cx);
        if opened {
            window.blur(cx);
            window.dismiss_virtual_keyboard();
        }
        opened
    }

    /// A tap at `event`, before the text hears of it: on a name, or on a web
    /// link. Whether it was taken: words held selected, and what is open over
    /// the text, come first.
    pub(super) fn phone_tap(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let on_name = self.editor.read(cx).selection().is_empty()
            && self.link_under(event.position, cx).is_some();
        if !on_name && self.menu_tap(event, window, cx) {
            return true;
        }
        if event.click_count != 1
            || self.editor.read(cx).holds_selection()
            || self.menu.is_some()
            || self.card.is_some()
            || self.relate.composing()
        {
            return false;
        }
        if let Some((chapter, id)) = self.link_under(event.position, cx) {
            // One whose entry is in Recently Deleted opens nothing: the tap
            // is on the text.
            return self.go_to_link(chapter, &id, window, cx);
        }
        let url = self.editor.update(cx, |e, _| {
            let at = e.text_at(event.position)?;
            let doc = &e.book().chapters.get(at.chapter)?.doc;
            (at.offset < doc.max_cursor())
                .then(|| doc.marks_before(at.offset + 1).link().map(str::to_owned))?
        });
        match url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
            Some(url) => {
                cx.open_url(&url);
                true
            }
            None => false,
        }
    }

    /// A finger held at `at`: a name's card, or the sentence there. Whether
    /// it was taken.
    fn phone_hold(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((chapter, id)) = self.link_under(at, cx)
            && self.show_card(chapter, id, cx)
        {
            return true;
        }
        self.phone.formats = false;
        self.phone.holding = self.editor.update(cx, |e, cx| e.hold_at(at, window, cx));
        self.phone.holding
    }

    // ----- a name's card ---------------------------------------------------------------

    /// The open name's card, at the window's foot.
    pub(super) fn phone_card(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let OpenCard { chapter, id, facts } = self.card.clone()?;
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let mut about = div()
            .px(px(20.))
            .pt(px(16.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        KindMark::new("dr-editor-phone-card-mark", facts.mark).when_some(
                            facts.color.as_deref().and_then(crate::link_card::rgb),
                            |mark, color| mark.color(color),
                        ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_role(Role::Structure)
                            .type_px(s.title, s.line_title)
                            .text_color(p.ink(1).solid())
                            .child(facts.title.clone()),
                    )
                    .child(
                        div()
                            .max_w(gpui::relative(0.45))
                            .truncate()
                            .font_role(Role::Ui)
                            .type_px(s.caption, s.line_caption)
                            .text_color(p.ink(4).solid())
                            .child(facts.tags.join(" · ")),
                    ),
            );
        if let Some(path) = facts.asset.as_ref().and_then(|a| a.picture.clone()) {
            about = about.child(
                div()
                    .w_full()
                    .h(px(200.))
                    .mt(px(10.))
                    .child(img(path).size_full().object_fit(ObjectFit::Contain)),
            );
        }
        let line = || {
            div()
                .font_role(Role::Structure)
                .type_px(s.body, 26.)
                .text_color(p.ink(2).solid())
        };
        if !facts.summary.is_empty() {
            about = about.child(
                line()
                    .debug_selector(|| "dr-editor-phone-card-summary".into())
                    .mt(px(8.))
                    .child(dr_ui::text::wrapped(facts.summary.clone())),
            );
        }
        for (key, value) in &facts.facts {
            about = about.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap(px(12.))
                    .mt(px(8.))
                    .child(
                        div()
                            .w(px(72.))
                            .flex_none()
                            .font_role(Role::Ui)
                            .type_px(s.caption, 26.)
                            .text_color(p.ink(4).solid())
                            .child(dr_ui::text::wrapped(key.clone())),
                    )
                    .child(
                        line()
                            .flex_1()
                            .min_w_0()
                            .child(dr_ui::text::wrapped(value.clone())),
                    ),
            );
        }
        for module in &facts.lines {
            about = about.child(div().mt(px(8.)).child(dr_view_module_look::Line::new(
                SharedString::from(format!("dr-editor-phone-card-line-{}", module.module)),
                module.value.clone(),
                module.values.clone(),
            )));
        }
        let strings = crate::file_host::strings(cx);
        let open = cx.entity();
        let mut buttons = div()
            .px(px(8.))
            .py(px(6.))
            .flex()
            .flex_row()
            .child(card_button(
                "dr-editor-phone-card-open",
                Icon::OpenBook,
                strings.open,
                &theme,
                move |window, cx| {
                    open.update(cx, |a, cx| {
                        a.close_card();
                        a.go_to_link(chapter, &id, window, cx);
                        cx.notify();
                    })
                },
            ));
        if facts.target.kind == dr_model::kind::EntityKind::Entry
            && let Some(host) = cx.try_global::<Host>()
        {
            let (comment, agent) = (host.comment.clone(), host.agent.clone());
            let entry = facts.target.id.clone();
            let title = facts.title.clone();
            let (first, second) = (cx.entity(), cx.entity());
            buttons = buttons
                .child(card_button(
                    "dr-editor-phone-card-comment",
                    Icon::Comment,
                    strings.slash_comment,
                    &theme,
                    move |window, cx| {
                        first.update(cx, |a, cx| a.put_card_away(cx));
                        comment(&entry, window, cx);
                    },
                ))
                .child(card_button(
                    "dr-editor-phone-card-agent",
                    Icon::Shikigami,
                    strings.hand_to_agent,
                    &theme,
                    move |window, cx| {
                        second.update(cx, |a, cx| a.put_card_away(cx));
                        agent(title.clone(), window, cx);
                    },
                ));
        }
        let content = div()
            .flex()
            .flex_col()
            .child(about)
            .child(
                div()
                    .mx(px(16.))
                    .h(px(surface::HAIRLINE))
                    .bg(p.local_hairline()),
            )
            .child(buttons);
        let close = cx.entity();
        Some(touch::sheet(
            "dr-editor-phone-card",
            content,
            Rc::new(move |_, cx| close.update(cx, |a, cx| a.put_card_away(cx))),
            window,
            cx,
        ))
    }

    fn put_card_away(&mut self, cx: &mut Context<Self>) {
        self.close_card();
        cx.notify();
    }
}

/// Takes the last step of `assist`'s text back, or makes it `again`: as ⌘Z
/// over it does, whether it has the keyboard or only words held selected.
pub fn step(assist: &Entity<Assist>, again: bool, window: &mut Window, cx: &mut App) {
    let focus = gpui::Focusable::focus_handle(assist.read(cx).editor.read(cx), cx);
    if again {
        focus.dispatch_action(&actions::Redo, window, cx);
    } else {
        focus.dispatch_action(&actions::Undo, window, cx);
    }
}

/// What an item of the system's menu does. The edits are the text's own
/// commands, heard on the way by whatever hears them from a keyboard.
fn take_item(assist: &Entity<Assist>, taken: Taken, window: &mut Window, cx: &mut App) {
    let focus = gpui::Focusable::focus_handle(assist.read(cx).editor.read(cx), cx);
    match taken {
        Taken::Cut => focus.dispatch_action(&actions::Cut, window, cx),
        Taken::Copy => assist.update(cx, |a, cx| a.copy_selection(window, cx)),
        Taken::Paste => {
            // Over words held without the keyboard: the author writes here
            // from now on.
            window.focus(&focus, cx);
            focus.dispatch_action(&actions::Paste, window, cx);
        }
        Taken::SelectAll => {
            focus.dispatch_action(&actions::SelectAll, window, cx);
            assist.update(cx, |_, cx| {
                cx.defer_in(window, |a, window, cx| a.offer_menu(window, cx));
            });
        }
        Taken::Comment => {
            // Words of two entries at once have no comment of their own: it
            // is for the entry the caret is in, as from the row.
            if !assist.update(cx, |a, cx| a.comment_selection(cx))
                && let Some(entry) = assist.read(cx).entry(cx)
                && let Some(comment) = cx.try_global::<Host>().map(|host| host.comment.clone())
            {
                comment(&entry, window, cx);
            }
        }
        Taken::Agent => assist.update(cx, |a, cx| a.hand_over_selection(window, cx)),
    }
}

/// One of the equal buttons along a phone card's foot.
pub fn card_button(
    id: &'static str,
    icon: Icon,
    label: SharedString,
    theme: &Theme,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (p, s) = (theme.palette, theme.scale);
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex_1()
        .min_w_0()
        .h(px(46.))
        .rounded_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .active(|el| el.bg(p.wash_hover()))
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .font_role(Role::Ui)
        .type_px(s.label, 22.)
        .text_color(p.ink(1).solid())
        .on_click(move |_, window, cx| press(window, cx))
        .child(sand::icon(icon, 18., p.ink(2).solid()))
        .child(div().truncate().child(label))
}

/// Laid under the text: a finger held on it.
pub(super) fn finger(assist: Entity<Assist>) -> impl IntoElement {
    canvas(
        |bounds, window, cx| {
            touch::is_phone(cx).then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
        },
        move |_, hitbox, window, _| {
            let Some(hitbox) = hitbox else { return };
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble {
                    return;
                }
                if e.phase == TouchPhase::Started {
                    if hitbox.is_hovered(window)
                        && assist.update(cx, |a, cx| a.phone_hold(e.start_position, window, cx))
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                } else if assist.read(cx).phone.holding {
                    assist.update(cx, |a, cx| {
                        let ended = e.phase != TouchPhase::Moved;
                        a.phone.holding = !ended;
                        a.editor.update(cx, |p, cx| {
                            if ended {
                                p.hold_ended();
                            } else {
                                p.hold_moved(e.position, cx);
                            }
                        });
                        if e.phase == TouchPhase::Ended {
                            a.offer_menu(window, cx);
                        }
                    });
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}
