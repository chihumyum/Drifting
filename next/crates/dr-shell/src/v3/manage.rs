//! What the left column shows while its Tabs are managed (`kernel-v5.md` §5,
//! the second Tab prototype, 2026-11-15): the project's structure.
//! 「全部」, the whole entry tree, and the book while the project has one.
//! What a Tab can be mounted on (the root, an entry with 「层级」 or
//! 「收别处的条目」 on, the book) and no Tab shows yet is lit: drawn at full
//! strength, with the ring under the pointer, and it drags into the Tab row
//! to add a Tab. The rest is faint, has no ring and does not drag: leaves,
//! and what a Tab already shows. A click adds nothing. Lit is neither the
//! brush frame (2026-12-06: in the left column that says entries live right
//! in that level) nor the still glass ring (where the keyboard is, KB).
//! Views are not listed: a Tab cannot mount a view (DV, 2026-11-16, author:
//! 「左栏不能挂视图，视图和底栏是绑定的。」).
use super::entry_target;
use crate::{pages::PageViewHost, strings::t};
use dr_i18n::keys;
use dr_ui::{
    Theme,
    components::{DraggedPill, Pill, SandCell, SectionHeader, scroll_y},
    sand::{self, Icon},
    tokens::space,
};
use dr_workspace::commands::v3::types::TabMount;
use gpui::{prelude::*, *};
use std::{collections::BTreeSet, rc::Rc};

/// How far a level of the tree is indented.
const INDENT: f32 = 14.0;

/// Something from the structure dragged toward the Tab row.
#[derive(Clone)]
pub struct MountDrag {
    /// The column it came from.
    pub owner: EntityId,
    pub mount: TabMount,
    pub name: SharedString,
}

pub struct Structure {
    host: PageViewHost,
    /// The column this structure belongs to (what a drag carries).
    owner: EntityId,
    /// The 「条目」 section, folded.
    folded: bool,
    /// Entries whose own entries are folded away.
    shut: BTreeSet<String>,
}

fn is_draggable(v: &crate::book::v3::BookV3, id: &str) -> bool {
    v.has_below(id)
}

fn default_shut(v: &crate::book::v3::BookV3) -> BTreeSet<String> {
    fn walk(
        v: &crate::book::v3::BookV3,
        ids: &[String],
        path: &mut Vec<String>,
        shut: &mut BTreeSet<String>,
    ) -> bool {
        let mut any_draggable = false;
        for id in ids {
            if v.entry(id).is_none() || path.contains(id) {
                continue;
            }
            let children = v
                .levels
                .get(id)
                .map(|l| l.children.as_slice())
                .unwrap_or(&[]);
            let has_live_children = children
                .iter()
                .any(|c| v.entry(c).is_some() && !path.contains(c) && c != id);
            let child_draggable = if has_live_children {
                path.push(id.clone());
                let found = walk(v, children, path, shut);
                path.pop();
                found
            } else {
                false
            };
            if has_live_children && !child_draggable {
                shut.insert(id.clone());
            }
            if is_draggable(v, id) || child_draggable {
                any_draggable = true;
            }
        }
        any_draggable
    }

    let mut shut = BTreeSet::new();
    let mut path = Vec::new();
    walk(v, &v.roots, &mut path, &mut shut);
    shut
}

impl Structure {
    pub fn new(host: PageViewHost, owner: EntityId) -> Self {
        let shut = host.book.v3().map(default_shut).unwrap_or_default();
        Self {
            host,
            owner,
            folded: false,
            shut,
        }
    }

    /// Resets the fold state to the default: open down to the lowest draggable
    /// level, non-draggable leaves folded away.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.shut = self.host.book.v3().map(default_shut).unwrap_or_default();
        self.folded = false;
        cx.notify();
    }

    /// Takes the latest book; redraws when it changed.
    pub fn sync(&mut self, host: PageViewHost, cx: &mut Context<Self>) {
        let changed = !Rc::ptr_eq(&self.host.book, &host.book) || self.host.book_id != host.book_id;
        let reset = self.host.book_id != host.book_id
            || (self.host.book.v3().is_none() && host.book.v3().is_some());
        self.host = host;
        if reset {
            self.shut = self.host.book.v3().map(default_shut).unwrap_or_default();
            self.folded = false;
        }
        if changed {
            cx.notify();
        }
    }

    /// What the structure shows, for the debug bridge and tests: each row's
    /// id, whether it is lit (a Tab can be added from it) and its depth.
    pub fn state(&self) -> serde_json::Value {
        let Some(v) = self.host.book.v3() else {
            return serde_json::Value::Null;
        };
        let mut rows = vec![serde_json::json!({
            "row": "root", "lit": !self.mounted(&TabMount::Root), "depth": 0,
        })];
        if !self.folded {
            for (id, depth) in self.tree() {
                let lit =
                    is_draggable(v, &id) && !self.mounted(&TabMount::Entry { entry: id.clone() });
                rows.push(serde_json::json!({ "row": id, "lit": lit, "depth": depth }));
            }
        }
        if v.project.book.is_some() {
            rows.push(serde_json::json!({
                "row": "book", "lit": !self.mounted(&TabMount::Book), "depth": 0,
            }));
        }
        serde_json::json!({ "rows": rows, "folded": [self.folded] })
    }

    /// Folds or opens the entry `id`'s own entries (tests and the bridge).
    pub fn toggle(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.shut.remove(id) {
            self.shut.insert(id.to_owned());
        }
        cx.notify();
    }

    fn mounted(&self, mount: &TabMount) -> bool {
        self.host
            .book
            .v3()
            .is_some_and(|v| v.project.tabs.iter().any(|t| &t.mount == mount))
    }

    /// The live entries in tree order, each with its depth, leaving out
    /// what lives under a folded entry. A cycle in the stored tree stops at
    /// the entry it comes back to.
    fn tree(&self) -> Vec<(String, usize)> {
        let Some(v) = self.host.book.v3() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut path: Vec<String> = Vec::new();
        fn walk(
            v: &crate::book::v3::BookV3,
            ids: &[String],
            depth: usize,
            shut: &BTreeSet<String>,
            path: &mut Vec<String>,
            out: &mut Vec<(String, usize)>,
        ) {
            for id in ids {
                if v.entry(id).is_none() || path.contains(id) {
                    continue;
                }
                out.push((id.clone(), depth));
                if shut.contains(id) {
                    continue;
                }
                if let Some(level) = v.levels.get(id) {
                    path.push(id.clone());
                    walk(v, &level.children, depth + 1, shut, path, out);
                    path.pop();
                }
            }
        }
        walk(v, &v.roots, 0, &self.shut, &mut path, &mut out);
        out
    }

    /// A section head: its name and the fold chevron at its right end.
    fn section_head(
        &self,
        id: &'static str,
        label: SharedString,
        folded: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let ink = theme.palette.ink(3).solid();
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .aria_expanded(!folded)
            .pt(px(space::S3))
            .pb(px(space::S1))
            .cursor_pointer()
            .child(
                SectionHeader::new(label)
                    .pad_x(space::S4)
                    .trailing(sand::icon(
                        if folded {
                            Icon::ChevronRight
                        } else {
                            Icon::ChevronDown
                        },
                        11.0,
                        ink,
                    )),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.folded = !this.folded;
                cx.notify();
            }))
            .into_any_element()
    }

    /// One row: lit and draggable when `mount` can be added, faint and
    /// without the pointer's ring otherwise. `fold` is `Some(open)` for an
    /// entry with entries under it.
    #[allow(clippy::too_many_arguments)]
    fn row(
        &self,
        id: String,
        cell: SandCell,
        depth: usize,
        fold: Option<bool>,
        mount: Option<TabMount>,
        name: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let ink = theme.palette.ink(3).solid();
        let lit = mount.as_ref().is_some_and(|m| !self.mounted(m));
        let lead_id = SharedString::from(format!("v3-structure-fold-{id}"));
        let fold_selector = lead_id.clone();
        let fold_id = id.clone();
        let lead = div()
            .id(lead_id)
            .w(px(if theme.touch() { 30.0 } else { 12.0 }))
            .when(theme.touch(), |el| el.h_full())
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .when_some(fold, |el, open| {
                el.debug_selector(move || fold_selector.to_string())
                    .cursor_pointer()
                    .child(sand::icon(
                        if open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        10.0,
                        ink,
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle(&fold_id, cx);
                    }))
            });
        let owner = self.owner;
        let selector = format!("v3-structure-row-{id}");
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            // A row is read out by its name, like the rows of a level's list.
            .role(gpui::Role::Group)
            .aria_label(name.clone())
            .relative()
            .pl(px(depth.min(8) as f32 * INDENT))
            .child(cell.lead(lead).disabled(!lit))
            .when(lit, |el| el.child(dr_ui::touch::carried()))
            .when(!lit, |el| el.opacity(0.45))
            .when_some(mount.filter(|_| lit), |el, mount| {
                el.cursor_grab().on_drag(
                    MountDrag {
                        owner,
                        mount,
                        name: name.clone(),
                    },
                    |drag, _, window, cx| {
                        let at = window.mouse_position();
                        cx.new(|_| DraggedPill::new(Pill::new(drag.name.clone()), at))
                    },
                )
            })
            .into_any_element()
    }
}

impl Render for Structure {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let book = self.host.book.clone();
        let Some(v) = book.v3() else {
            return div().into_any_element();
        };
        let all = t(cx, keys::v3_shell::OUTERMOST);
        let mut list = scroll_y("v3-structure")
            .size_full()
            .px(px(8.0))
            .pb(px(8.0))
            .flex()
            .flex_col()
            .child(self.row(
                "root".into(),
                SandCell::new("v3-structure-root", all.clone()).icon(Icon::Layers),
                0,
                None,
                Some(TabMount::Root),
                all,
                window,
                cx,
            ));
        list = list.child(self.section_head(
            "v3-structure-entries",
            t(cx, keys::v3_tabs::ENTRIES),
            self.folded,
            window,
            cx,
        ));
        if !self.folded {
            for (id, depth) in self.tree() {
                let Some(entry) = v.entry(&id) else {
                    continue;
                };
                let (mark, color) = entry_target(&id)
                    .map(|target| book.mark(&target))
                    .unwrap_or((sand::Kind::Element, None));
                let has_children = v.levels.get(&id).is_some_and(|l| !l.children.is_empty());
                let mount = is_draggable(v, &id).then(|| TabMount::Entry { entry: id.clone() });
                let cell = SandCell::new(
                    SharedString::from(format!("v3-structure-entry-{id}")),
                    entry.title.clone(),
                )
                .mark(mark)
                .color_opt(color);
                let name: SharedString = entry.title.clone().into();
                let fold = has_children.then(|| !self.shut.contains(&id));
                list = list.child(self.row(id, cell, depth, fold, mount, name, window, cx));
            }
        }
        if v.project.book.is_some() {
            let name = t(cx, keys::v3_tabs::BOOK);
            list = list.child(div().pt(px(8.0))).child(self.row(
                "book".into(),
                SandCell::new("v3-structure-book", name.clone()).mark(sand::Kind::All),
                0,
                None,
                Some(TabMount::Book),
                name,
                window,
                cx,
            ));
        }
        list.into_any_element()
    }
}
