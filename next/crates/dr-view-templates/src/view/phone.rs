//! A template on a phone (docs/rust-rewrite/phone.md): a page over the
//! workspace with its name, mark, switches and modules, each module a page
//! of its own over that. The draft, its checks and its one save are the
//! editor's; a page left without 「保存」 stores what was changed, as the
//! structure's floating panel does.

use dr_shell::v3::touch_form::{self as form, Choice as Pick, Row};
use dr_ui::touch;

use super::*;

/// A page over the template's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Module(String),
    /// 「写给 Agent」.
    Agent,
}

/// A card at the window's foot.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sheet {
    /// 「添加模块」.
    Add,
    /// A module held: what else can be done to it.
    Held(String),
    /// What kind of value a module's field takes.
    Type(String, String),
}

#[derive(Default)]
pub(super) struct Phone {
    /// The pages over the template's, the top one last.
    parts: Vec<Part>,
    sheet: Option<Sheet>,
    /// 「保存」: once it is stored the page goes.
    pub(super) close_after_save: Option<gpui::AnyWindowHandle>,
}

/// What a module of `kind` looks like in 「添加模块」.
fn kind_icon(kind: &str) -> Icon {
    match kind {
        "prose" => Icon::MovableType,
        "kv" => Icon::ViewList,
        "patches" => Icon::StickyNote,
        "plot_grid" => Icon::ViewGrid,
        "children" => Icon::Layers,
        "long_text" => Icon::FileText,
        "number" => Icon::ListOrdered,
        "date" => Icon::Ri,
        "select" => Icon::Check,
        "multi_select" => Icon::Checklist,
        "image" => Icon::Image,
        "entity_ref" => Icon::KnotLinks,
        "aliases" => Icon::NameSeal,
        _ => Icon::FmtParagraph,
    }
}

impl TemplateEditor {
    /// Drawn as a phone's page: laid over the workspace, never as a paper.
    pub(super) fn on_phone(&self, cx: &App) -> bool {
        self.compact.is_some() && touch::is_phone(cx)
    }

    /// The pages open over the template's (tests, the bridge).
    pub fn parts(&self) -> &[Part] {
        &self.phone.parts
    }

    /// 「保存」 took: the page goes, as in the prototype.
    pub(super) fn close_if_asked(&mut self, cx: &mut Context<Self>) {
        if self.error.is_some() {
            self.phone.close_after_save = None;
            return;
        }
        if let Some(window) = self.phone.close_after_save.take()
            && let Some(close) = self.compact.as_ref().map(|c| c.close.clone())
        {
            cx.defer(move |cx| {
                window.update(cx, |_, window, cx| close(window, cx)).ok();
            });
        }
    }

    fn show_part(&mut self, part: Part, cx: &mut Context<Self>) {
        self.phone.parts.push(part);
        cx.notify();
    }

    fn show_sheet(&mut self, sheet: Option<Sheet>, cx: &mut Context<Self>) {
        self.phone.sheet = sheet;
        cx.notify();
    }

    pub(super) fn render_phone(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut pages = vec![self.phone_template(window, cx)];
        for part in self.phone.parts.clone() {
            pages.extend(match part {
                Part::Module(id) => self.phone_module(&id, window, cx),
                Part::Agent => Some(self.phone_agent(window, cx)),
            });
        }
        let sheet = self.phone_sheet(window, cx);
        div()
            .id("k5-phone")
            .key_context("K5Template")
            .track_focus(&self.focus)
            .absolute()
            .inset_0()
            .font_role(Role::Ui)
            .children(pages)
            .children(sheet)
            .into_any_element()
    }

    fn phone_template(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let this = cx.weak_entity();
        // A change to the draft from a row.
        let change = |f: fn(&mut TemplateEditor)| {
            let this = this.clone();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    f(this);
                    cx.notify();
                })
                .ok();
            }
        };
        let mut parts = Vec::new();
        parts.extend(self.phone_error(&theme, window, cx));

        let name = self.field(Binding::Name, t(cx, k::TEMPLATE_NAME), false, window, cx);
        let about = self.field(
            Binding::AgentDescription,
            t(cx, k::DESCRIPTION),
            false,
            window,
            cx,
        );
        let marks = this.clone();
        let mark = form::row(
            Row::new("k5-mark", t(cx, k::MARK))
                .mark(
                    dr_shell::book::v3::mark(self.draft.mark.as_deref(), &self.draft.id),
                    self.draft.color.as_deref().and_then(color::parse_hex),
                )
                .chooses(move |window, cx| {
                    marks
                        .update(cx, |this, cx| this.show_marks(window, cx))
                        .ok();
                }),
            window,
            cx,
        );
        parts.push(form::card(
            "k5-phone-head",
            [
                form::line(t(cx, k::TEMPLATE_NAME), name, &theme),
                mark,
                form::line(t(cx, k::DESCRIPTION), about, &theme),
            ],
            &theme,
        ));

        let accept = self.draft.settings.accept.unwrap_or(false);
        parts.push(form::rows(
            "k5-phone-switches",
            [
                Row::new("k5-toggle-level", t(cx, k::LEVEL))
                    .note(t(cx, k::LEVEL_HINT))
                    .switch(
                        self.draft.level,
                        change(|this| this.draft.level = !this.draft.level),
                    ),
                Row::new("k5-toggle-accept", t(cx, k::ACCEPT)).switch(
                    accept,
                    change(|this| {
                        let on = this.draft.settings.accept.unwrap_or(false);
                        this.draft.settings.accept = Some(!on);
                    }),
                ),
                Row::new("k5-toggle-linkable", t(cx, k::LINKABLE)).switch(
                    self.draft.linkable,
                    change(|this| this.draft.linkable = !this.draft.linkable),
                ),
            ],
            window,
            cx,
        ));

        let add = this.clone();
        parts.push(
            form::head(
                t(cx, k::MODULES),
                Some(
                    div()
                        .debug_selector(|| "k5-add-module".into())
                        .child(
                            Button::new("k5-add-module", t(cx, k::ADD_MODULE))
                                .text()
                                .icon(Icon::Plus)
                                .on_click(move |_, _, cx| {
                                    add.update(cx, |this, cx| {
                                        this.show_sheet(Some(Sheet::Add), cx)
                                    })
                                    .ok();
                                }),
                        )
                        .into_any_element(),
                ),
                &theme,
            )
            .into_any_element(),
        );
        let rows: Vec<_> = self
            .draft
            .modules
            .iter()
            .map(|module| self.phone_module_row(module, cx))
            .collect();
        if !rows.is_empty() {
            parts.push(form::rows("k5-phone-modules", rows, window, cx));
        }

        let agent = this.clone();
        parts.push(form::rows(
            "k5-phone-agent",
            [
                Row::new("k5-for-agent", t(cx, k::FOR_AGENT)).opens(move |_, cx| {
                    agent
                        .update(cx, |this, cx| this.show_part(Part::Agent, cx))
                        .ok();
                }),
            ],
            window,
            cx,
        ));

        let title = if self.creating {
            t(cx, k::NEW_TEMPLATE)
        } else {
            self.draft.name.clone().into()
        };
        let close = self.compact.as_ref().map(|c| c.close.clone());
        let save = Button::new("k5-save", t(cx, common::SAVE))
            .text()
            .busy(self.saving)
            .disabled(!self.can_save())
            .on_click(cx.listener(|this, _, window, cx| {
                this.phone.close_after_save = Some(window.window_handle());
                this.save(cx);
            }));
        touch::Page::new(
            "k5-template",
            title,
            form::back_label(cx),
            move |window, cx| {
                if let Some(close) = &close {
                    close(window, cx);
                }
            },
        )
        .act(div().debug_selector(|| "k5-save".into()).child(save))
        .render(form::body("k5-phone-body", false, parts, cx), window, cx)
    }

    /// A save that was refused, or a template changed elsewhere meanwhile:
    /// what happened, and the stored one back.
    fn phone_error(
        &self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let conflict = self.error?;
        let this = cx.weak_entity();
        let words = t(
            cx,
            if conflict {
                k::CONFLICT
            } else {
                common::SAVE_FAILED
            },
        );
        let line = div()
            .id("k5-phone-error")
            .role(gpui::Role::Alert)
            .aria_label(words.clone())
            .py(px(14.0))
            .type_px(theme.scale.body, theme.scale.line_body)
            .text_color(theme.palette.danger.solid())
            .child(words)
            .into_any_element();
        let mut lines = vec![line];
        if !self.creating {
            lines.push(form::row(
                Row::new("k5-restore", t(cx, k::RESTORE)).opens(move |_, cx| {
                    this.update(cx, |this, cx| this.restore(cx)).ok();
                }),
                window,
                cx,
            ));
        }
        Some(form::card("k5-phone-refused", lines, theme))
    }

    fn phone_module_row(&self, module: &ModuleSpec, cx: &mut Context<Self>) -> Row {
        let this = cx.weak_entity();
        let (id, held) = (module.id.clone(), module.id.clone());
        let on_hold = this.clone();
        let row = Row::new(format!("k5-module-{id}"), module.name.clone()).held(move |_, cx| {
            on_hold
                .update(cx, |this, cx| {
                    this.show_sheet(Some(Sheet::Held(held.clone())), cx)
                })
                .ok();
        });
        if module.kind == "custom" {
            let kind = self.custom_kind(module, cx);
            // One of my modules opens its workbench.
            if self.follows(module) == Some(true)
                && let Some(bench) = module.config.module.as_ref().and_then(|m| m.parse().ok())
            {
                let ws = self.host.workspace.clone();
                let bench = Target::Module(bench);
                return row.value(kind).opens(move |_, cx| {
                    ws.update(cx, |ws, cx| ws.open(bench.clone(), Open::KEEP, cx))
                        .ok();
                });
            }
            return row.value(kind).opens(move |_, cx| {
                this.update(cx, |this, cx| this.show_part(Part::Module(id.clone()), cx))
                    .ok();
            });
        }
        // The kind, only where the name does not already say it.
        let kind = type_label(&module.kind, cx);
        let row = if kind.as_ref() == module.name.as_str() {
            row
        } else {
            row.value(kind)
        };
        row.opens(move |_, cx| {
            this.update(cx, |this, cx| this.show_part(Part::Module(id.clone()), cx))
                .ok();
        })
    }

    /// The page of one part, its way back to the template's.
    fn part_page(
        &self,
        id: &'static str,
        name: SharedString,
        cx: &mut Context<Self>,
    ) -> touch::Page {
        let this = cx.weak_entity();
        touch::Page::new(id, name, form::back_label(cx), move |window, cx| {
            this.update(cx, |this, cx| {
                this.phone.parts.pop();
                // The keyboard goes with the field it wrote in.
                this.focus.focus(window, cx);
                cx.notify();
            })
            .ok();
        })
    }

    fn phone_module(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let module = self.draft.modules.iter().find(|m| m.id == id)?.clone();
        let theme = Theme::of(window, cx);
        let this = cx.weak_entity();
        let mut parts = Vec::new();
        if !module.config.defs.is_empty() {
            parts.push(form::head(t(cx, k::FIELDS), None, &theme).into_any_element());
        }
        for field in &module.config.defs {
            let (m, f) = (id.to_owned(), field.id.clone());
            let name = self.field(
                Binding::FieldName(m.clone(), f.clone()),
                t(cx, k::FIELD_NAME),
                false,
                window,
                cx,
            );
            let kind = this.clone();
            let sheet = Sheet::Type(m.clone(), f.clone());
            let kind = form::pressed(
                SharedString::from(format!("k5-field-type-{m}-{f}")),
                Some(Rc::new(move |_, cx| {
                    kind.update(cx, |this, cx| this.show_sheet(Some(sheet.clone()), cx))
                        .ok();
                })),
                window,
                cx,
            );
            let selector = format!("k5-field-type-{m}-{f}");
            let label = type_label(&field.field_type, cx);
            let mut lines = vec![
                div()
                    .min_h(px(54.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .type_px(theme.scale.body, theme.scale.line_body)
                    .text_color(theme.palette.ink(1).solid())
                    .child(name)
                    .child(
                        kind.debug_selector(move || selector.clone())
                            .role(gpui::Role::Button)
                            .aria_label(label.clone())
                            .h(px(44.0))
                            .flex()
                            .flex_none()
                            .items_center()
                            .gap(px(6.0))
                            .type_px(theme.scale.label, theme.scale.line_caption)
                            .text_color(theme.palette.ink(3).solid())
                            .child(label)
                            .child(sand::icon(
                                Icon::ChevronDown,
                                14.0,
                                theme.palette.ink(4).solid(),
                            )),
                    )
                    .into_any_element(),
            ];
            if matches!(field.field_type.as_str(), "select" | "multi_select") {
                let input = self.field(
                    Binding::Options(m.clone(), f.clone()),
                    t(cx, k::OPTIONS),
                    true,
                    window,
                    cx,
                );
                lines.push(form::text(t(cx, k::OPTIONS), None, input, &theme));
            }
            if matches!(
                field.field_type.as_str(),
                "text" | "long_text" | "number" | "date" | "select"
            ) {
                let long = field.field_type == "long_text";
                let label = t(cx, k::DEFAULT_VALUE);
                let input = self.field(
                    Binding::DefaultValue(m.clone(), f.clone()),
                    label.clone(),
                    long,
                    window,
                    cx,
                );
                lines.push(if long {
                    form::text(label, None, input, &theme)
                } else {
                    form::line(label, input, &theme)
                });
            }
            parts.push(form::card(
                SharedString::from(format!("k5-field-{f}")),
                lines,
                &theme,
            ));
        }
        if module.kind == "prose" {
            let count = this.clone();
            let counted = id.to_owned();
            let boilerplate = self.field(
                Binding::ProseBoilerplate(id.to_owned()),
                t(cx, k::DEFAULT_PROSE),
                true,
                window,
                cx,
            );
            parts.push(form::card(
                "k5-phone-prose",
                [
                    form::row(
                        Row::new(format!("k5-in-book-toggle-{id}"), t(cx, k::IN_BOOK)).switch(
                            module.config.in_book,
                            move |_, cx| {
                                count
                                    .update(cx, |this, cx| {
                                        if let Some(m) =
                                            this.draft.modules.iter_mut().find(|m| m.id == counted)
                                        {
                                            m.config.in_book = !m.config.in_book;
                                        }
                                        cx.notify();
                                    })
                                    .ok();
                            },
                        ),
                        window,
                        cx,
                    ),
                    form::text(
                        t(cx, k::DEFAULT_PROSE),
                        Some(t(cx, k::DEFAULT_PROSE_HINT)),
                        boilerplate,
                        &theme,
                    ),
                ],
                &theme,
            ));
        }
        let name = self.field(
            Binding::ModuleName(id.to_owned()),
            t(cx, k::MODULE_NAME),
            false,
            window,
            cx,
        );
        let about = self.field(
            Binding::ModuleInstructions(id.to_owned()),
            t(cx, k::MODULE_INSTRUCTIONS),
            false,
            window,
            cx,
        );
        parts.push(form::card(
            "k5-phone-module",
            [
                form::line(t(cx, k::MODULE_NAME), name, &theme),
                form::line(t(cx, k::MODULE_INSTRUCTIONS), about, &theme),
            ],
            &theme,
        ));
        // Someone else's module, not one of mine yet.
        if module.kind == "custom"
            && self.follows(&module) == Some(false)
            && let Some(theirs) = module.config.module.clone()
        {
            parts.push(form::rows(
                "k5-phone-adopt",
                [Row::new(
                    format!("k5-custom-adopt-{id}"),
                    t(cx, keys::module_bench::ADOPT),
                )
                .opens(move |_, cx| {
                    this.update(cx, |this, cx| this.adopt(theirs.clone(), cx))
                        .ok();
                })],
                window,
                cx,
            ));
        }
        Some(
            self.part_page("k5-module-page", module.name.into(), cx)
                .render(form::body("k5-module-body", false, parts, cx), window, cx),
        )
    }

    /// 「写给 Agent」: what the Agent reads of the template and of each of
    /// its modules, and the whole of it as the Agent sees it.
    fn phone_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let name = self.field(Binding::AgentName, t(cx, k::NAME), false, window, cx);
        let words = self.field(
            Binding::AgentInstructions,
            t(cx, k::INSTRUCTIONS),
            true,
            window,
            cx,
        );
        let mut parts = vec![form::card(
            "k5-phone-guidance",
            [
                form::line(t(cx, k::NAME), name, &theme),
                form::text(t(cx, k::INSTRUCTIONS), None, words, &theme),
            ],
            &theme,
        )];
        let modules: Vec<_> = self
            .draft
            .modules
            .clone()
            .into_iter()
            .map(|module| {
                let field = self.field(
                    Binding::ModuleInstructions(module.id),
                    format!("{} · {}", t(cx, k::MODULE_INSTRUCTIONS), module.name).into(),
                    false,
                    window,
                    cx,
                );
                form::line(module.name, field, &theme)
            })
            .collect();
        if !modules.is_empty() {
            parts.push(form::head(t(cx, k::MODULE_INSTRUCTIONS), None, &theme).into_any_element());
            parts.push(form::card("k5-phone-module-guidance", modules, &theme));
        }
        let this = cx.weak_entity();
        let mut preview = vec![form::row(
            Row::new("k5-agent-preview", t(cx, k::AGENT_PREVIEW)).chooses(move |_, cx| {
                this.update(cx, |this, cx| this.toggle_preview(cx)).ok();
            }),
            window,
            cx,
        )];
        if self.preview_open {
            preview.push(
                div()
                    .py(px(12.0))
                    .font_role(Role::Index)
                    .type_px(theme.scale.caption, theme.scale.line_body)
                    .text_color(theme.palette.ink(2).solid())
                    .child(self.preview_body(cx))
                    .into_any_element(),
            );
        }
        parts.push(form::card("k5-phone-preview", preview, &theme));
        self.part_page("k5-agent-page", t(cx, k::FOR_AGENT), cx)
            .render(form::body("k5-agent-body", false, parts, cx), window, cx)
    }

    fn phone_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let this = cx.weak_entity();
        if let Some((picker, _)) = self.marks.clone() {
            let theme = Theme::of(window, cx);
            let close: touch::Close = Rc::new(move |_, cx| {
                this.update(cx, |this, cx| {
                    this.marks = None;
                    cx.notify();
                })
                .ok();
            });
            let content = form::sheet_body(t(cx, k::MARK), &theme).child(picker);
            return Some(touch::sheet("k5-mark-sheet", content, close, window, cx));
        }
        let close: touch::Close = {
            let this = this.clone();
            Rc::new(move |_, cx| {
                this.update(cx, |this, cx| this.show_sheet(None, cx)).ok();
            })
        };
        match self.phone.sheet.clone()? {
            Sheet::Add => Some(self.add_sheet(close, window, cx)),
            Sheet::Held(id) => {
                let module = self.draft.modules.iter().find(|m| m.id == id)?;
                let name = module.name.clone();
                let content = form::sheet_body(name, &Theme::of(window, cx)).child(
                    MenuItem::new("k5-remove-module", Icon::Trash, t(cx, common::DELETE))
                        .danger()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.modules.retain(|m| m.id != id);
                            this.show_sheet(None, cx);
                        })),
                );
                Some(touch::sheet("k5-module-sheet", content, close, window, cx))
            }
            Sheet::Type(m, f) => {
                let def = self
                    .draft
                    .modules
                    .iter()
                    .find(|x| x.id == m)?
                    .config
                    .defs
                    .iter()
                    .find(|x| x.id == f)?;
                let mut kinds = model::FIELDS.to_vec();
                if !kinds.contains(&def.field_type.as_str()) {
                    kinds.push(&def.field_type);
                }
                let picks = kinds
                    .into_iter()
                    .map(|kind| {
                        let (this, m, f) = (this.clone(), m.clone(), f.clone());
                        let to = kind.to_owned();
                        Pick::new(
                            kind_icon(kind),
                            type_label(kind, cx),
                            kind == def.field_type,
                            move |_, cx| {
                                this.update(cx, |this, cx| {
                                    this.set_field_type(&m, &f, &to);
                                    cx.notify();
                                })
                                .ok();
                            },
                        )
                    })
                    .collect();
                let title = def.name.clone();
                Some(form::choices(
                    "k5-type-sheet",
                    title,
                    picks,
                    Vec::new(),
                    close,
                    window,
                    cx,
                ))
            }
        }
    }

    /// 「添加模块」: the built-in kinds, my modules the template has not got,
    /// a new one of mine.
    fn add_sheet(
        &self,
        close: touch::Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = Theme::of(window, cx);
        let mut content = form::sheet_body(t(cx, k::ADD_MODULE), &theme);
        for kind in self.addable() {
            if Some(&kind) == model::FIELDS.first() {
                content = content
                    .child(dr_ui::components::menu::separator(theme.palette))
                    .child(dr_ui::components::menu::section_label(
                        t(cx, k::FIELDS),
                        &theme,
                    ));
            }
            content = content.child(
                MenuItem::new(
                    SharedString::from(format!("k5-pick-{kind}")),
                    kind_icon(kind),
                    type_label(kind, cx),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.add_module(kind, cx);
                    this.show_sheet(None, cx);
                })),
            );
        }
        let mine = self.addable_mine();
        if !mine.is_empty() {
            content = content
                .child(dr_ui::components::menu::separator(theme.palette))
                .child(dr_ui::components::menu::section_label(
                    t(cx, keys::module_bench::MY_MODULES),
                    &theme,
                ));
        }
        for summary in mine {
            content = content.child(
                MenuItem::new(
                    SharedString::from(format!("k5-pick-module-{}", summary.id)),
                    Icon::Stitched,
                    summary.name.clone(),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.add_my_module(&summary);
                    this.show_sheet(None, cx);
                })),
            );
        }
        content = content
            .child(dr_ui::components::menu::separator(theme.palette))
            .child(
                MenuItem::new(
                    "k5-new-module",
                    Icon::Plus,
                    t(cx, keys::module_bench::NEW_MODULE),
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.show_sheet(None, cx);
                    this.new_module(cx);
                })),
            );
        touch::sheet("k5-add-sheet", content, close, window, cx)
    }
}
