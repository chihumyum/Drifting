//! 「原来的内容」 at the foot of an entry's page: what the entry keeps that
//! its template has no place for (another template switched to, a module or a
//! field taken out of it, the template deleted). Nothing of it is lost, and
//! it is back in place under a template that has its modules
//! (`kernel-v4.md`, 「换模板不删数据」); here it is one line, folded until
//! pressed, and only read. Drawn only while there is something.
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use dr_i18n::keys;
use dr_shell::{
    book::{Book, v3::BookV3},
    strings::t,
    v3::{EntryHost, Rendered},
};
use dr_ui::{
    Theme,
    components::paper,
    fonts::{self, Role},
    sand::{self, Icon},
    style::DrStyled,
};
use dr_workspace::{
    Actor, Workspace, WsError,
    commands::{
        EntityIn,
        v3::{
            content::{self, Grid, Patch},
            module::{In, ModuleList, ModuleRead, ProseIn, ProseRead},
            types::{FieldValue, ModuleSpec},
        },
    },
};
use gpui::{prelude::*, *};

use crate::fields::v3::option_label;

/// The section's debug selector, and that of what it holds, open.
pub const LINE: &str = "v3-retained";
pub const BODY: &str = "v3-retained-body";

pub fn register(cx: &mut App) {
    dr_shell::v3::add_entry_foot_part(cx, |host, _, cx| {
        let view = cx.new(|cx| Retained::new(host, cx));
        let (weak, shown) = (view.downgrade(), view.downgrade());
        Some(
            Rendered::new(view)
                .on_refresh(move |book, cx| {
                    let _ = weak.update(cx, |v, cx| v.refresh(book, cx));
                })
                .on_reveal(move |_, _, cx| {
                    let _ = shown.update(cx, |v, cx| v.open(cx));
                }),
        )
    });
}

/// What a module no template places keeps outside the entry's own record.
struct Kept {
    module: String,
    patches: Vec<Patch>,
    grid: Option<Grid>,
    text: Vec<String>,
}

pub struct Retained {
    host: EntryHost,
    kept: Vec<Kept>,
    open: bool,
    reading: bool,
    stale: bool,
}

/// One thing kept: what it was called, and what it says (`None`: a switch
/// left on).
struct Line {
    label: SharedString,
    says: Option<SharedString>,
}

impl Retained {
    fn new(host: EntryHost, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            host,
            kept: Vec::new(),
            open: false,
            reading: false,
            stale: false,
        };
        view.reload(cx);
        view
    }

    fn refresh(&mut self, book: Rc<Book>, cx: &mut Context<Self>) {
        self.host.page.book = book;
        self.reload(cx);
        cx.notify();
    }

    /// Unfolds what is kept: something in it was asked for.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.open = true;
        cx.notify();
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.reading {
            self.stale = true;
            return;
        }
        self.reading = true;
        let lib = self.host.page.library.clone();
        let (book, entry) = (self.host.page.book_id.clone(), self.host.entry.clone());
        let job = cx.background_spawn(async move { read(&lib, &book, &entry) });
        cx.spawn(async move |this, cx| {
            let result = job.await;
            this.update(cx, |v, cx| {
                v.reading = false;
                match result {
                    Ok(kept) => v.kept = kept,
                    Err(e) => log::warn!("what an entry keeps outside its template: {e}"),
                }
                if std::mem::take(&mut v.stale) {
                    v.reload(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// By module, what is kept; a module left with nothing in it is none.
    fn groups(&self, cx: &App) -> Vec<(SharedString, Vec<Line>)> {
        let Some(v) = self.host.page.book.v3() else {
            return Vec::new();
        };
        let Some(entry) = v.entry(&self.host.entry) else {
            return Vec::new();
        };
        let here = |module: &str, kind: &str| {
            v.template_of(&entry.id)
                .and_then(|t| t.modules.iter().find(|m| m.id == module))
                .filter(|m| m.kind == kind)
        };
        let mut out: BTreeMap<&str, Vec<Line>> = BTreeMap::new();
        for (module, values) in &entry.fields {
            let placed: BTreeSet<&str> = here(module, "fields")
                .map(|m| m.config.defs.iter().map(|d| d.id.as_str()).collect())
                .unwrap_or_default();
            let lines = values
                .iter()
                .filter(|(field, _)| !placed.contains(field.as_str()))
                .filter_map(|(field, value)| {
                    let def = specs(v, module)
                        .flat_map(|m| &m.config.defs)
                        .find(|d| &d.id == field);
                    Some(Line {
                        label: def.map_or(field, |d| &d.name).clone().into(),
                        says: said(v, def.map(|d| d.field_type.as_str()), value, cx)?,
                    })
                });
            out.entry(module).or_default().extend(lines);
        }
        for (module, rows) in &entry.kv {
            if here(module, "kv").is_none() {
                let rows = rows.iter().filter(|r| !blank(&r.key) || !blank(&r.value));
                out.entry(module)
                    .or_default()
                    .extend(rows.map(|r| line(&r.key, &r.value)));
            }
        }
        for (module, files) in &entry.media {
            if here(module, "media").is_none() {
                out.entry(module)
                    .or_default()
                    .extend(files.iter().map(|f| line(&file(v, &f.asset), &f.caption)));
            }
        }
        for kept in &self.kept {
            let lines = out.entry(&kept.module).or_default();
            if here(&kept.module, "patches").is_none() {
                lines.extend(kept.patches.iter().map(|p| {
                    let said = Some(&p.body).filter(|b| !blank(b));
                    line(
                        p.title.as_deref().unwrap_or_default(),
                        said.or(p.source_text.as_ref()).map_or("", String::as_str),
                    )
                }));
            }
            if here(&kept.module, "plot_grid").is_none()
                && let Some(grid) = &kept.grid
            {
                let name = |of: &[content::Line], id: &str| {
                    let line = of.iter().find(|l| l.id == id)?;
                    (!blank(&line.label)).then(|| line.label.clone())
                };
                let cells = grid.cells.iter().filter(|c| !blank(&c.text));
                lines.extend(cells.map(|c| {
                    let at = [name(&grid.rows, &c.row), name(&grid.columns, &c.column)];
                    let at: Vec<String> = at.into_iter().flatten().collect();
                    line(&at.join(" · "), &c.text)
                }));
            }
            if here(&kept.module, "prose").is_none() {
                lines.extend(kept.text.iter().map(|text| line("", text)));
            }
        }
        out.into_iter()
            .filter(|(_, lines)| !lines.is_empty())
            .map(|(module, lines)| {
                let name = specs(v, module).next().map(|m| m.name.clone());
                (name.unwrap_or_default().into(), lines)
            })
            .collect()
    }
}

/// `module` as the book's templates have it, those in Recently Deleted too.
fn specs<'a>(v: &'a BookV3, module: &'a str) -> impl Iterator<Item = &'a ModuleSpec> {
    v.templates
        .iter()
        .flat_map(|t| &t.modules)
        .filter(move |m| m.id == module)
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

fn line(label: &str, says: &str) -> Line {
    Line {
        label: label.to_owned().into(),
        says: Some(says.to_owned().into()),
    }
}

/// The name of a file of the book.
fn file(v: &BookV3, asset: &str) -> String {
    v.materials
        .iter()
        .find(|m| m.id == asset)
        .or_else(|| v.media_items.get(asset))
        .map_or_else(|| asset.to_owned(), |m| m.title.clone())
}

/// What a field's value says; nothing for one that is empty or off.
fn said(
    v: &BookV3,
    kind: Option<&str>,
    value: &FieldValue,
    cx: &App,
) -> Option<Option<SharedString>> {
    let says: SharedString = match value {
        FieldValue::Null | FieldValue::Bool(false) => return None,
        FieldValue::Bool(true) => return Some(None),
        FieldValue::Number(n) => n.to_string().into(),
        FieldValue::List(all) => {
            let all = all.iter().map(|one| option_label(one, cx));
            all.collect::<Vec<_>>().join(" · ").into()
        }
        FieldValue::Text(text) => match kind {
            Some("select") => option_label(text, cx),
            Some("image") => file(v, text).into(),
            Some("entity_ref") => v
                .entry(text)
                .map(|e| &e.title)
                .or_else(|| v.trashed_titles.get(text))
                .unwrap_or(text)
                .clone()
                .into(),
            _ => text.clone().into(),
        },
    };
    (!blank(&says)).then_some(Some(says))
}

/// The modules of `entry` its template does not have, with what they keep
/// in the book beside the entry.
fn read(lib: &Workspace, book: &str, entry: &str) -> Result<Vec<Kept>, WsError> {
    let modules = lib.run::<ModuleList>(
        &Actor::User,
        EntityIn {
            book: book.to_owned(),
            id: entry.to_owned(),
        },
    )?;
    let mut out = Vec::new();
    for module in modules.output {
        let placed = module
            .definition
            .as_ref()
            .is_some_and(|d| d.kind == "prose");
        let mut kept = Kept {
            module: module.id.clone(),
            patches: Vec::new(),
            grid: None,
            text: Vec::new(),
        };
        if module.retained {
            let data = lib.run::<ModuleRead>(
                &Actor::User,
                In {
                    book: book.to_owned(),
                    entry: entry.to_owned(),
                    module: module.id.clone(),
                },
            )?;
            kept.patches = data.output.patches;
            kept.grid = data.output.grid;
        }
        if module.prose_doc.is_some() && !placed {
            let text = lib.run::<ProseRead>(
                &Actor::User,
                ProseIn {
                    book: book.to_owned(),
                    owner: entry.to_owned(),
                    module: module.id,
                    template: false,
                },
            )?;
            let said = text.output.paragraphs.into_iter().map(|p| p.text);
            kept.text = said.filter(|text| !blank(text)).collect();
        }
        if !kept.patches.is_empty() || kept.grid.is_some() || !kept.text.is_empty() {
            out.push(kept);
        }
    }
    Ok(out)
}

impl Render for Retained {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups = self.groups(cx);
        if groups.is_empty() {
            return div().into_any_element();
        }
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let names = groups.iter().map(|(name, _)| name.to_string());
        let names: Vec<_> = names.filter(|n| !blank(n)).collect();
        let press = div()
            .id(LINE)
            .debug_selector(|| LINE.into())
            .min_h(px(if theme.touch() { 44.0 } else { 22.0 }))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(t(cx, keys::k4_pages::RETAINED))
            .aria_expanded(self.open)
            .on_click(cx.listener(|v, _, _, cx| {
                v.open = !v.open;
                cx.notify();
            }))
            .child(paper::label(t(cx, keys::k4_pages::RETAINED), &theme).flex_none())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_role(Role::Ui)
                    .type_px(s.caption, s.line_caption)
                    .text_color(p.ink(4).solid())
                    .when(!self.open, |el| el.child(names.join(" · "))),
            )
            .child(sand::icon(
                if self.open {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                },
                16.0,
                p.ink(3).solid(),
            ));
        let body = self.open.then(|| {
            let groups = groups.into_iter().map(|(name, lines)| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(!blank(&name), |el| {
                        el.child(
                            div()
                                .weight(fonts::weight::MEDIUM)
                                .text_color(p.ink(2).solid())
                                .child(name),
                        )
                    })
                    .children(lines.into_iter().map(|line| {
                        let says = match line.says {
                            Some(says) => div().child(says),
                            None => div().child(sand::icon(Icon::Check, 12.0, p.ink(2).solid())),
                        };
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(14.0))
                            .when(!blank(&line.label), |el| {
                                el.child(
                                    div()
                                        .w(px(84.0))
                                        .flex_none()
                                        .text_color(p.ink(3).solid())
                                        .child(line.label),
                                )
                            })
                            .child(says.flex_1().min_w_0())
                    }))
            });
            div().debug_selector(|| BODY.into()).child(paper::slip(
                "v3-retained-slip",
                &theme,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .type_px(s.body, s.line_body)
                    .children(groups.collect::<Vec<_>>()),
            ))
        });
        div()
            .flex()
            .flex_col()
            .gap(px(paper::LABEL_GAP))
            .child(press)
            .children(body)
            .into_any_element()
    }
}
