//! What the author opened in the filled panel's right column, each a tab
//! after 「引用」 and 「上下文」 ([`super::aside`]): the entry, file or
//! comment a reply or 「引用」 names, in the temporary editor the other filled
//! views use; a draft; a side chat; and the page of 「＋」 ([`super::plus`]).
//! The tabs of entries and files stay when another conversation is shown;
//! the drafts and side chats are the conversation's and go with it.
use super::*;

use dr_i18n::keys::super_element::isles as k_isles;
use dr_model::id::BlockId;
use dr_shell::{
    nav::{Lines, Target},
    pages::PageViewHost,
};
use dr_ui::components::{side_sheet_header, side_sheet_page};
use dr_view_material::{MediaKind, MediaPage};
use dr_view_peek::{EntryPeek, Facts, Graph, PeekEvent};

use super::aside::Tab;
use crate::markdown::LinkTo;

/// Where in a page the tab opens.
#[derive(Clone, Debug, Default)]
pub(super) struct Spot {
    pub lines: Option<Lines>,
    /// A comment to show where it stands.
    pub comment: Option<String>,
}

pub(super) enum What {
    Entry {
        peek: Entity<EntryPeek>,
        _sub: Subscription,
    },
    File {
        id: String,
        page: Entity<MediaPage>,
    },
    Draft(String),
    Side(Entity<AgentPanel>),
    New(plus::NewTab),
}

impl What {
    /// Whether it is laid out for a page's width, not a list's.
    fn is_page(&self) -> bool {
        matches!(self, What::Entry { .. } | What::File { .. })
    }

    /// Whether it is the conversation's own.
    fn is_the_conversations(&self) -> bool {
        matches!(self, What::Draft(_) | What::Side(_))
    }
}

/// A tab the author opened.
pub(super) struct Opened {
    pub serial: u64,
    pub what: What,
    /// The tab shown when it was opened: where closing it goes back to.
    from: Tab,
}

impl AgentPanel {
    fn page_host(&self, cx: &App) -> Option<PageViewHost> {
        let ws = self.ws.upgrade()?;
        let ws = ws.read(cx);
        (self.book.as_ref().map(BookId::as_str) == Some(ws.book_id.as_str())).then_some(())?;
        Some(PageViewHost {
            workspace: self.ws.clone(),
            library: ws.library.clone()?,
            book_id: ws.book_id.clone(),
            book: ws.book.clone(),
        })
    }

    /// Whether what this panel names opens in its right column.
    pub(super) fn docks(&self) -> bool {
        self.fill_width.is_some()
    }

    pub(super) fn opened(&self, serial: u64) -> Option<&Opened> {
        self.aside.opened.iter().find(|o| o.serial == serial)
    }

    /// What the tab shown holds, when the author opened it.
    pub(super) fn opened_now(&self) -> Option<&Opened> {
        match self.aside.tab {
            Tab::Opened(serial) => self.opened(serial),
            Tab::References | Tab::Context => None,
        }
    }

    /// Whether a page (an entry, a file) is open: the column is as wide as
    /// one while it is.
    pub(super) fn has_page(&self) -> bool {
        self.aside.opened.iter().any(|o| o.what.is_page())
    }

    /// Puts `what` in a tab of its own and shows it. The page of 「＋」, where
    /// it was asked for, gives its tab.
    pub(super) fn open_tab(&mut self, what: What, cx: &mut Context<Self>) -> u64 {
        self.aside.serial += 1;
        let serial = self.aside.serial;
        let tab = self.aside.tab;
        let place = match tab {
            Tab::Opened(at) => self
                .aside
                .opened
                .iter()
                .position(|o| o.serial == at && matches!(o.what, What::New(_))),
            _ => None,
        };
        match place {
            Some(at) => {
                let place = &mut self.aside.opened[at];
                place.serial = serial;
                place.what = what;
            }
            None => self.aside.opened.push(Opened {
                serial,
                what,
                from: tab,
            }),
        }
        self.show_opened(serial, cx);
        serial
    }

    /// Shows an open tab, and the column when it is closed: it closes again
    /// with the last of these tabs unless the author meanwhile asked for it.
    pub(super) fn show_opened(&mut self, serial: u64, cx: &mut Context<Self>) {
        // 「＋」 asked from its own page for something open already.
        if let Some(now) = self.opened_now()
            && now.serial != serial
            && matches!(now.what, What::New(_))
        {
            let new = now.serial;
            self.aside.opened.retain(|o| o.serial != new);
        }
        self.aside.tab = Tab::Opened(serial);
        self.aside.save_menu = false;
        self.aside.selection.clear();
        if !self.aside_shown(cx) {
            self.aside.lent = true;
        }
        cx.notify();
    }

    /// Closes a tab and goes back to the one it was opened from.
    pub fn close_tab(&mut self, serial: u64, cx: &mut Context<Self>) {
        let Some(at) = self.aside.opened.iter().position(|o| o.serial == serial) else {
            return;
        };
        let gone = self.aside.opened.remove(at);
        if self.aside.tab == Tab::Opened(serial) {
            let back = |tab: &Tab| match tab {
                Tab::Opened(serial) => self.opened(*serial).is_some(),
                _ => true,
            };
            self.aside.tab = if back(&gone.from) {
                gone.from
            } else {
                Tab::default()
            };
            self.aside.save_menu = false;
            self.aside.selection.clear();
        }
        if self.aside.opened.is_empty() {
            self.aside.lent = false;
        }
        cx.notify();
    }

    /// Another conversation, or (`all`) another book or library.
    pub(super) fn drop_tabs(&mut self, all: bool, cx: &mut Context<Self>) {
        let gone: Vec<u64> = self
            .aside
            .opened
            .iter()
            .filter(|o| all || o.what.is_the_conversations())
            .map(|o| o.serial)
            .collect();
        for serial in gone {
            self.close_tab(serial, cx);
        }
    }

    /// Opens `target` in the right column, or shows the tab it is in; false
    /// when there is no page for it.
    pub(super) fn dock(
        &mut self,
        target: &Target,
        spot: Spot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if dr_shell::release::is_releasing(cx) {
            return false;
        }
        let Some(host) = self.page_host(cx) else {
            return false;
        };
        if !host.book.exists(target) {
            return false;
        }
        match target {
            Target::Entry { id, module } => {
                let Some(facts) = Facts::of(&host.book, id.as_str(), &Graph::default(), &|_| false)
                else {
                    return false;
                };
                let open = self.aside.opened.iter().find_map(|o| match &o.what {
                    What::Entry { peek, .. } if peek.read(cx).subject() == Some(id.as_str()) => {
                        Some((o.serial, peek.clone()))
                    }
                    _ => None,
                });
                let peek = match open {
                    Some((serial, peek)) => {
                        self.show_opened(serial, cx);
                        peek
                    }
                    None => {
                        let peek = cx.new(|cx| EntryPeek::new(Some(host), cx).in_tab());
                        let sub = cx.subscribe_in(&peek, window, |panel, _, event, window, cx| {
                            if let PeekEvent::Pick(id) = event
                                && let Some(target) = Target::from_key(&format!("entry:{id}"))
                            {
                                panel.dock(&target, Spot::default(), window, cx);
                            }
                        });
                        self.open_tab(
                            What::Entry {
                                peek: peek.clone(),
                                _sub: sub,
                            },
                            cx,
                        );
                        peek
                    }
                };
                if let Some(comment) = &spot.comment {
                    dr_shell::ReviewFocus::jump(comment, cx);
                }
                let module = module.as_ref().map(ToString::to_string);
                peek.update(cx, |peek, cx| {
                    peek.show_sheet_at(facts, module, spot.lines, cx)
                });
            }
            Target::Material(id) => {
                let id = id.to_string();
                let Some(kind) = host
                    .book
                    .material_info(&id)
                    .and_then(|m| MediaKind::parse(&m.kind))
                else {
                    return false;
                };
                if let Some(comment) = &spot.comment {
                    dr_shell::ReviewFocus::jump(comment, cx);
                }
                let open = self.aside.opened.iter().find_map(|o| match &o.what {
                    What::File { id: shown, .. } if *shown == id => Some(o.serial),
                    _ => None,
                });
                match open {
                    Some(serial) => self.show_opened(serial, cx),
                    None => {
                        let page = cx.new(|cx| {
                            MediaPage::new(id.clone(), kind, host, window, cx).in_sheet(true)
                        });
                        self.open_tab(What::File { id, page }, cx);
                    }
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Opens what a link in a reply names, beside the conversation when the
    /// panel is filled and on the paper when it is not.
    pub(super) fn follow_link(
        &mut self,
        link: DeepLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = match link.to {
            LinkTo::Comment(id) => {
                self.change(&data::ChangeTarget::comment(id), false, window, cx);
                return;
            }
            LinkTo::Page(target) => target,
        };
        let Some(blocks) = link.blocks else {
            self.open_page(&target, None, window, cx);
            return;
        };
        self.open_passage(target, blocks, window, cx);
    }

    /// The page at `lines`; gone lines leave the page.
    pub(super) fn open_page(
        &mut self,
        target: &Target,
        lines: Option<Lines>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let spot = Spot {
            lines,
            comment: None,
        };
        if self.docks() && self.dock(target, spot, window, cx) {
            return;
        }
        if let Some(ws) = self.ws.upgrade() {
            ws.update(cx, |ws, cx| {
                if ws.book.exists(target) {
                    ws.open(target.clone(), Open::KEEP, cx);
                }
            });
        }
    }

    /// Paragraphs of a prose module (2026-12-17): the module with those
    /// paragraphs in view and selected, as a copied position link opens
    /// them; when they are gone (deleted, or the link was wrong), the module.
    fn open_passage(
        &mut self,
        target: Target,
        (first, last): (BlockId, BlockId),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Target::Entry {
            id,
            module: Some(module),
        } = &target
        else {
            self.open_page(&target, None, window, cx);
            return;
        };
        let Some(host) = self.page_host(cx) else {
            return;
        };
        let entity = dr_model::v3::EntityLinkV3 {
            target: id.to_string(),
            kind: dr_model::kind::EntityKind::Entry,
            module: Some(module.clone()),
            block: Some(first),
            end_block: Some(last),
            manual: true,
        };
        let (library, book) = (host.library, host.book_id);
        let scope = std::ptr::from_ref(library.library()) as usize;
        let read_book = book.clone();
        let resolved = cx
            .background_executor()
            .spawn(async move { dr_editor::v3_link::resolve(&library, &read_book, &entity) });
        cx.spawn_in(window, async move |this, cx| {
            let address = resolved.await;
            let _ = this.update_in(cx, |panel, window, cx| {
                // Still the book the link was pressed in.
                let same = panel.page_host(cx).is_some_and(|host| {
                    host.book_id == book
                        && std::ptr::from_ref(host.library.library()) as usize == scope
                });
                if !same || dr_shell::release::is_releasing(cx) {
                    return;
                }
                let lines = address
                    .as_ref()
                    .ok()
                    .and_then(|address| address.lines)
                    // The end is given even for one paragraph: the body
                    // selects it, so the author sees which one is meant.
                    .map(|(start, end)| Lines {
                        start,
                        end: Some(end),
                    });
                if panel.docks() {
                    panel.open_page(&target, lines, window, cx);
                    return;
                }
                let opened = address.is_ok_and(|address| {
                    panel.ws.upgrade().is_some_and(|ws| {
                        ws.update(cx, |ws, cx| {
                            ws.open_link(&address.format("drifting"), window, cx)
                        })
                    })
                });
                if !opened {
                    panel.open_page(&target, None, window, cx);
                }
            });
        })
        .detach();
    }

    /// Esc in a filled panel: closes the tab shown, if the author opened
    /// it. A side chat's stays (words may be waiting in it). Whether there
    /// was something to close.
    pub(crate) fn close_dock(&mut self, cx: &mut Context<Self>) -> bool {
        if self.continuity.shown.is_some() {
            if !self.memory_is_edited(cx) {
                self.close_memory(cx);
                cx.notify();
            }
            return true;
        }
        if !self.aside_shown(cx) {
            return false;
        }
        let Some(serial) = self
            .opened_now()
            .filter(|o| !matches!(o.what, What::Side(_)))
            .map(|o| o.serial)
        else {
            return false;
        };
        self.close_tab(serial, cx);
        true
    }

    /// Esc in the composer, which keeps the key to itself: closes the open
    /// 「模型与推理」 menu, else what [`Self::close_dock`] closes.
    pub(super) fn composer_escape(&mut self, cx: &mut Context<Self>) {
        if self.config.open {
            self.close_config(cx);
        } else if let Some(main) = self.beside.as_ref().and_then(WeakEntity::upgrade) {
            main.update(cx, |main, cx| main.close_dock(cx));
        } else {
            self.close_dock(cx);
        }
    }

    /// The book changed: the open pages follow it, and one whose entry or
    /// file is gone closes.
    pub(super) fn refresh_dock(&mut self, cx: &mut Context<Self>) {
        if self.aside.opened.is_empty() {
            return;
        }
        let host = self.page_host(cx);
        let mut gone = Vec::new();
        for opened in &self.aside.opened {
            match &opened.what {
                What::Entry { peek, .. } => {
                    let id = peek.read(cx).subject().map(str::to_owned);
                    let facts = host
                        .as_ref()
                        .zip(id)
                        .and_then(|(h, id)| Facts::of(&h.book, &id, &Graph::default(), &|_| false));
                    if facts.is_none() {
                        gone.push(opened.serial);
                        continue;
                    }
                    let host = host.clone();
                    peek.update(cx, |peek, cx| {
                        peek.set_host(host, cx);
                        peek.update_facts(facts, cx);
                    });
                }
                // The page follows the library itself.
                What::File { id, .. }
                    if host
                        .as_ref()
                        .is_none_or(|h| h.book.material_info(id).is_none()) =>
                {
                    gone.push(opened.serial);
                }
                _ => {}
            }
        }
        for serial in gone {
            self.close_tab(serial, cx);
        }
    }

    /// The entry or file in the tab shown.
    pub fn docked(&self, cx: &App) -> Option<String> {
        match &self.opened_now()?.what {
            What::Entry { peek, .. } => peek.read(cx).subject().map(|id| format!("entry:{id}")),
            What::File { id, .. } => Some(format!("material:{id}")),
            _ => None,
        }
    }

    /// What a tab is called.
    pub(super) fn opened_name(&self, what: &What, cx: &App) -> SharedString {
        let untitled = || t(cx, dr_i18n::keys::top_timeline::untitled::LIBRARY_ITEM);
        let named = |name: &str| {
            let name = name.trim();
            (!name.is_empty()).then(|| SharedString::from(name.to_owned()))
        };
        match what {
            What::Entry { peek, .. } => peek
                .read(cx)
                .facts()
                .and_then(|facts| named(&facts.name))
                .unwrap_or_else(untitled),
            What::File { id, .. } => self.file_title(id, cx),
            What::Draft(id) => self
                .aside
                .drafts
                .iter()
                .find(|draft| draft.id == *id)
                .and_then(|draft| named(&draft.title))
                .unwrap_or_else(|| t(cx, dr_i18n::keys::agent_aside::DRAFT)),
            What::Side(side) => side.read(cx).side_name(cx),
            What::New(_) => t(cx, dr_i18n::keys::agent_aside::NEW_TAB),
        }
    }

    fn file_title(&self, id: &str, cx: &App) -> SharedString {
        self.book_view
            .as_ref()
            .and_then(|book| book.material_info(id))
            .map(|m| m.title.clone())
            .filter(|name| !name.trim().is_empty())
            .map(Into::into)
            .unwrap_or_else(|| t(cx, dr_i18n::keys::top_timeline::untitled::LIBRARY_ITEM))
    }

    pub(super) fn file_sheet(
        &self,
        id: String,
        page: Entity<MediaPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let title = self.file_title(&id, cx);
        let leading = div()
            .min_w_0()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                sand::KindMark::new("agent-sheet-mark", sand::Kind::Material)
                    .color(p.ink(2))
                    .scale(13.0 / 14.0),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_shrink_1()
                    .truncate()
                    .font_role(Role::Structure)
                    .type_px(s.secondary, s.line_caption)
                    .weight(weight::BOLD)
                    .text_color(p.ink(1).solid())
                    .child(title),
            )
            .into_any_element();
        let actions = vec![
            Button::new("se-sheet-open-tab", t(cx, k_isles::island::OPEN_IN_TAB))
                .text()
                .small()
                .on_click(cx.listener(move |panel, _, _, cx| {
                    let target = Target::from_key(&format!("material:{id}"));
                    if let (Some(ws), Some(target)) = (panel.ws.upgrade(), target) {
                        ws.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
                    }
                }))
                .into_any_element(),
        ];
        let header = side_sheet_header(leading, actions, window, cx);
        let body = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(page)
            .into_any_element();
        side_sheet_page("agent-sheet", header, body, window, cx)
    }
}
