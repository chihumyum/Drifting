//! What a filled panel opens beside the conversation: the entry, file or
//! comment a reply or 「引用」 names, in the temporary editor sheet the other
//! filled columns use, without leaving the fill. The sheet takes the right
//! column's place while it is open.
use super::*;
use std::rc::Rc;

use dr_i18n::keys::super_element::isles as k_isles;
use dr_model::id::BlockId;
use dr_shell::{
    nav::{Lines, Target},
    pages::PageViewHost,
};
use dr_ui::components::{
    DEFAULT_WIDTH_RATIO, SHEET_MIN_WIDTH, SheetResizeDrag, SideSheet, resize_ratio_from_drag,
    side_sheet_frame, side_sheet_header, side_sheet_width, with_side_sheet,
};
use dr_view_material::{MediaKind, MediaPage};
use dr_view_peek::{EntryPeek, Facts, Graph, PeekEvent};

use crate::markdown::LinkTo;

/// Where in a page the sheet opens.
#[derive(Clone, Debug, Default)]
pub(super) struct Spot {
    pub lines: Option<Lines>,
    /// A comment to show where it stands.
    pub comment: Option<String>,
}

enum Shown {
    Entry {
        peek: Entity<EntryPeek>,
        _sub: Subscription,
    },
    File {
        id: String,
        page: Entity<MediaPage>,
    },
}

pub(super) struct Dock {
    shown: Option<Shown>,
    /// The sheet's share of the panel, kept from one page to the next.
    ratio: f32,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            shown: None,
            ratio: DEFAULT_WIDTH_RATIO,
        }
    }
}

impl Dock {
    pub(super) fn is_open(&self) -> bool {
        self.shown.is_some()
    }

    /// How wide the open sheet is in a panel `total` wide.
    pub(super) fn width(&self, total: f32) -> Option<f32> {
        self.shown
            .is_some()
            .then(|| side_sheet_width(total, self.ratio, SHEET_MIN_WIDTH))
    }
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

    /// Whether what this panel names opens beside it.
    pub(super) fn docks(&self) -> bool {
        self.fill_width.is_some()
    }

    /// Opens `target` in the sheet; false when the sheet has no page for it.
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
                if !matches!(self.dock.shown, Some(Shown::Entry { .. })) {
                    let ratio = self.dock.ratio;
                    let peek = cx.new(|cx| {
                        let mut peek = EntryPeek::new(Some(host), cx);
                        peek.set_width_ratio(ratio);
                        peek
                    });
                    let sub = cx.subscribe_in(&peek, window, |panel, peek, event, window, cx| {
                        match event {
                            PeekEvent::Closed => {
                                panel.close_dock(cx);
                            }
                            PeekEvent::Resized => panel.dock.ratio = peek.read(cx).width_ratio(),
                            PeekEvent::Pick(id) => {
                                if let Some(target) = Target::from_key(&format!("entry:{id}")) {
                                    panel.dock(&target, Spot::default(), window, cx);
                                }
                            }
                            PeekEvent::Mode(_) => {}
                        }
                        cx.notify();
                    });
                    self.dock.shown = Some(Shown::Entry { peek, _sub: sub });
                }
                let Some(Shown::Entry { peek, .. }) = &self.dock.shown else {
                    return false;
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
                let same =
                    matches!(&self.dock.shown, Some(Shown::File { id: shown, .. }) if *shown == id);
                if !same {
                    let page = cx.new(|cx| {
                        MediaPage::new(id.clone(), kind, host, window, cx).in_sheet(true)
                    });
                    self.dock.shown = Some(Shown::File { id, page });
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

    /// Esc in a filled panel. Whether a sheet was open.
    pub(crate) fn close_dock(&mut self, cx: &mut Context<Self>) -> bool {
        let open = self.dock.shown.take().is_some();
        if open {
            cx.notify();
        }
        open
    }

    /// Esc in the composer, which keeps the key to itself: closes the open
    /// 「模型与推理」 menu, else the page open beside the conversation.
    pub(super) fn composer_escape(&mut self, cx: &mut Context<Self>) {
        if self.config.open {
            self.close_config(cx);
        } else if let Some(main) = self.beside.as_ref().and_then(WeakEntity::upgrade) {
            main.update(cx, |main, cx| main.close_dock(cx));
        } else {
            self.close_dock(cx);
        }
    }

    /// The book changed: the open page follows it, and closes when what it
    /// shows is gone.
    pub(super) fn refresh_dock(&mut self, cx: &mut Context<Self>) {
        let Some(shown) = &self.dock.shown else {
            return;
        };
        let host = self.page_host(cx);
        match shown {
            Shown::Entry { peek, .. } => {
                let peek = peek.clone();
                let id = peek.read(cx).subject().map(str::to_owned);
                let facts = host
                    .as_ref()
                    .zip(id)
                    .and_then(|(h, id)| Facts::of(&h.book, &id, &Graph::default(), &|_| false));
                if facts.is_none() {
                    self.close_dock(cx);
                    return;
                }
                peek.update(cx, |peek, cx| {
                    peek.set_host(host, cx);
                    peek.update_facts(facts, cx);
                });
            }
            Shown::File { id, .. } => {
                // The page follows the library itself.
                if host.is_none_or(|h| h.book.material_info(id).is_none()) {
                    self.close_dock(cx);
                }
            }
        }
    }

    pub fn docked(&self, cx: &App) -> Option<String> {
        match self.dock.shown.as_ref()? {
            Shown::Entry { peek, .. } => peek.read(cx).subject().map(|id| format!("entry:{id}")),
            Shown::File { id, .. } => Some(format!("material:{id}")),
        }
    }

    /// `main` with the open sheet beside it.
    pub(super) fn beside_dock(
        &self,
        main: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sheet = match &self.dock.shown {
            None => None,
            Some(Shown::Entry { peek, .. }) => {
                return dr_view_peek::with_sheet(main, Some(peek.clone()), cx);
            }
            Some(Shown::File { id, page }) => {
                Some(self.file_sheet(id.clone(), page.clone(), window, cx))
            }
        };
        let panel = cx.weak_entity();
        with_side_sheet(
            main,
            sheet.map(|sheet| SideSheet {
                ratio: self.dock.ratio,
                floor: SHEET_MIN_WIDTH,
                sheet,
                on_drag: Rc::new(move |event: &gpui::DragMoveEvent<SheetResizeDrag>, _, cx| {
                    if let Some(ratio) = resize_ratio_from_drag(event) {
                        let _ = panel.update(cx, |panel, cx| {
                            panel.dock.ratio = ratio;
                            cx.notify();
                        });
                    }
                }),
            }),
        )
    }

    fn file_sheet(
        &self,
        id: String,
        page: Entity<MediaPage>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let title: SharedString = self
            .book_view
            .as_ref()
            .and_then(|book| book.material_info(&id))
            .map(|m| m.title.clone())
            .filter(|name| !name.trim().is_empty())
            .map(Into::into)
            .unwrap_or_else(|| t(cx, dr_i18n::keys::top_timeline::untitled::LIBRARY_ITEM));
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
                        panel.close_dock(cx);
                        ws.update(cx, |ws, cx| ws.open(target, Open::KEEP, cx));
                    }
                }))
                .into_any_element(),
            Button::new("se-sheet-close", t(cx, k_isles::detail::CLOSE))
                .text()
                .small()
                .icon(sand::Icon::Close)
                .on_click(cx.listener(|panel, _, _, cx| {
                    panel.close_dock(cx);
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
        side_sheet_frame(
            "agent-sheet",
            t(cx, k_isles::island::RESIZE),
            header,
            body,
            window,
            cx,
        )
    }
}
