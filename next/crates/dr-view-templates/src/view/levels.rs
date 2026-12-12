use super::*;

pub(super) fn display_label(value: &str, cx: &App) -> SharedString {
    t(
        cx,
        match value {
            "grid" => k::GRID,
            "board" => k::BOARD,
            "island" => k::ISLAND,
            _ => k::LIST,
        },
    )
}
pub(super) fn format_label(value: &str, cx: &App) -> SharedString {
    t(
        cx,
        match value {
            "notes" => k::FORMAT_NOTES,
            "plain" => k::FORMAT_PLAIN,
            _ => k::FORMAT_FULL,
        },
    )
}

impl TemplateEditor {
    pub(super) fn reset_setting(&mut self, key: &str) {
        let settings = &mut self.draft.settings;
        match key {
            "default_template" => settings.default_template = None,
            "display" => settings.display = None,
            "auto_link" => settings.auto_link = None,
            "accept" => settings.accept = None,
            "home" => settings.home = None,
            "format_shortcuts" => settings.format_shortcuts = None,
            _ => {}
        }
    }
    fn setting_row(
        &self,
        key: &'static str,
        label: dr_i18n::Key,
        value: AnyElement,
        own: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = theme.density.page();
        let name = div()
            .w(px(170.))
            .flex_none()
            .child(dr_ui::text::wrapped(t(cx, label)));
        let mut restore = div().w(px(60.)).flex_none();
        if own {
            restore = restore.child(
                Button::new(
                    SharedString::from(format!("k5-restore-{key}")),
                    t(cx, k::RESTORE),
                )
                .small()
                .text()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.reset_setting(key);
                    cx.notify();
                })),
            );
        }
        div()
            .id(SharedString::from(format!("k5-setting-{key}")))
            .role(gpui::Role::Group)
            .aria_label(t(cx, label))
            .flex()
            .items_center()
            .gap(px(page.card_gap + 2.0))
            .child(name)
            .child(div().flex_1().min_w_0().child(value))
            .child(restore)
            .into_any_element()
    }
    fn bool_setting(
        &self,
        key: &'static str,
        label: dr_i18n::Key,
        inherits: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rail = theme.density.rail();
        let settings = &self.draft.settings;
        let own = match key {
            "auto_link" => settings.auto_link,
            "accept" => settings.accept,
            _ => None,
        };
        let entity = cx.entity();
        let control = div()
            .flex()
            .items_center()
            .gap(px(rail.pad_x))
            .child(
                div()
                    .id(SharedString::from(format!("k5-toggle-{key}")))
                    .role(gpui::Role::CheckBox)
                    .aria_label(t(cx, label))
                    .aria_toggled(if own.unwrap_or(false) {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .child(
                        Switch::new(
                            SharedString::from(format!("k5-switch-{key}")),
                            own.unwrap_or(false),
                        )
                        .on_change(move |value, _, cx| {
                            entity.update(cx, |this, cx| {
                                match key {
                                    "auto_link" => this.draft.settings.auto_link = Some(value),
                                    "accept" => this.draft.settings.accept = Some(value),
                                    _ => {}
                                };
                                cx.notify();
                            })
                        }),
                    ),
            )
            .children((inherits && own.is_none()).then(|| t(cx, k::INHERIT)));
        self.setting_row(
            key,
            label,
            control.into_any_element(),
            own.is_some(),
            theme,
            cx,
        )
    }
    fn template_options(&self) -> Vec<(String, String)> {
        let mut options: Vec<_> = self
            .host
            .book
            .v3()
            .into_iter()
            .flat_map(|book| &book.templates)
            .filter(|template| template.deleted_at.is_none() && template.id != self.draft.id)
            .map(|template| (template.id.clone(), template.name.clone()))
            .collect();
        options.push((self.draft.id.clone(), self.draft.name.clone()));
        options
    }
    /// 「新条目住在」: it follows 「收别处的条目」 (`kernel-v5.md` §16).
    pub(super) fn home_setting(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mut homes: Vec<(Option<String>, SharedString)> = vec![(None, t(cx, k::THIS_LEVEL))];
        if let Some(book) = self.host.book.v3() {
            homes.extend(
                book.entries
                    .iter()
                    .filter(|entry| book.levels.contains_key(&entry.id))
                    .map(|entry| (Some(entry.id.clone()), entry.title.clone().into())),
            );
        }
        let mut choices = vec![Choice::plain(t(cx, k::INHERIT))];
        choices.extend(homes.iter().map(|(_, label)| Choice::plain(label.clone())));
        let selected = self
            .draft
            .settings
            .home
            .as_ref()
            .and_then(|value| homes.iter().position(|(id, _)| id == value))
            .map_or(0, |ix| ix + 1);
        let entity = cx.entity();
        let select = self
            .select("k5-home", choices, selected)
            .on_change(move |ix, _, cx| {
                entity.update(cx, |this, cx| {
                    this.draft.settings.home = ix.checked_sub(1).map(|ix| homes[ix].0.clone());
                    cx.notify();
                })
            });
        self.setting_row(
            "home",
            k::HOME,
            select.into_any_element(),
            self.draft.settings.home.is_some(),
            theme,
            cx,
        )
    }
    /// 「收别处的条目」, beside the default 「层级」 (`kernel-v5.md` §16
    /// 「两个开关」).
    pub(super) fn accept_switch(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let rail = theme.density.rail();
        let on = self.draft.settings.accept.unwrap_or(false);
        let entity = cx.entity();
        div()
            .id("k5-accept")
            .role(gpui::Role::Group)
            .aria_label(t(cx, k::ACCEPT))
            .flex()
            .items_center()
            .gap(px(rail.pad_x))
            .child(
                div()
                    .id("k5-toggle-accept")
                    .role(gpui::Role::CheckBox)
                    .aria_label(t(cx, k::ACCEPT))
                    .aria_toggled(if on {
                        gpui::Toggled::True
                    } else {
                        gpui::Toggled::False
                    })
                    .child(
                        Switch::new("k5-switch-accept", on).on_change(move |value, _, cx| {
                            entity.update(cx, |this, cx| {
                                this.draft.settings.accept = Some(value);
                                cx.notify();
                            })
                        }),
                    ),
            )
            .child(t(cx, k::ACCEPT))
            .into_any_element()
    }
    pub(super) fn level_settings(&mut self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let page = theme.density.page();
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(page.row_pad_y + 5.0))
            .mt(px(page.sub_heading_top - 2.0))
            .child(SectionHeader::new(t(cx, k::THIS_LEVEL)).structure());
        let options = self.template_options();
        let mut choices = vec![
            Choice::plain(t(cx, k::INHERIT)),
            Choice::plain(t(cx, k::NONE)),
        ];
        choices.extend(options.iter().map(|(_, name)| Choice::plain(name.clone())));
        let selected = match &self.draft.settings.default_template {
            None => 0,
            Some(None) => 1,
            Some(Some(id)) => options
                .iter()
                .position(|(tid, _)| tid == id)
                .map_or(1, |ix| ix + 2),
        };
        let entity = cx.entity();
        let ids: Vec<_> = options.iter().map(|(id, _)| id.clone()).collect();
        let select = self
            .select("k5-default-template", choices, selected)
            .on_change(move |ix, _, cx| {
                entity.update(cx, |this, cx| {
                    this.draft.settings.default_template = match ix {
                        0 => None,
                        1 => Some(None),
                        _ => Some(Some(ids[ix - 2].clone())),
                    };
                    cx.notify();
                })
            });
        section = section.child(self.setting_row(
            "default_template",
            k::DEFAULT_TEMPLATE,
            select.into_any_element(),
            self.draft.settings.default_template.is_some(),
            theme,
            cx,
        ));
        let displays = ["list", "grid", "board", "island"];
        let mut choices = vec![Choice::plain(t(cx, k::INHERIT))];
        choices.extend(
            displays
                .iter()
                .map(|value| Choice::plain(display_label(value, cx))),
        );
        let selected = self
            .draft
            .settings
            .display
            .as_deref()
            .and_then(|value| displays.iter().position(|d| *d == value))
            .map_or(0, |ix| ix + 1);
        let entity = cx.entity();
        let select = self
            .select("k5-display", choices, selected)
            .on_change(move |ix, _, cx| {
                entity.update(cx, |this, cx| {
                    this.draft.settings.display = ix.checked_sub(1).map(|ix| displays[ix].into());
                    cx.notify();
                })
            });
        section = section.child(self.setting_row(
            "display",
            k::DISPLAY,
            select.into_any_element(),
            self.draft.settings.display.is_some(),
            theme,
            cx,
        ));
        // 「自动链接」 only manages what lives below: not shown while the
        // default 「层级」 is off (`kernel-v5.md` §16 「两个开关」).
        if self.draft.level {
            section = section.child(self.bool_setting("auto_link", k::AUTO_LINK, true, theme, cx));
        }
        let formats = ["full", "notes", "plain"];
        let mut choices = vec![Choice::plain(t(cx, k::INHERIT))];
        choices.extend(
            formats
                .iter()
                .map(|value| Choice::plain(format_label(value, cx))),
        );
        let selected = self
            .draft
            .settings
            .format_shortcuts
            .as_deref()
            .and_then(|value| formats.iter().position(|f| *f == value))
            .map_or(0, |ix| ix + 1);
        let entity = cx.entity();
        let select = self
            .select("k5-format", choices, selected)
            .on_change(move |ix, _, cx| {
                entity.update(cx, |this, cx| {
                    this.draft.settings.format_shortcuts =
                        ix.checked_sub(1).map(|ix| formats[ix].into());
                    cx.notify();
                })
            });
        section = section.child(self.setting_row(
            "format_shortcuts",
            k::FORMAT_SHORTCUTS,
            select.into_any_element(),
            self.draft.settings.format_shortcuts.is_some(),
            theme,
            cx,
        ));
        section.into_any_element()
    }
    pub(super) fn actions(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = Theme::of(window, cx);
        let (page, rail) = (theme.density.page(), theme.density.rail());
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(page.row_pad_y + 1.0))
            .mt(px(page.sub_heading_top - 2.0))
            .child(SectionHeader::new(t(cx, k::ACTIONS)).structure());
        let options = self.template_options();
        for verb in self.draft.verbs.clone() {
            let id = verb.id.clone();
            let name = self.field(
                Binding::ActionName(id.clone()),
                t(cx, k::ACTION_NAME),
                false,
                window,
                cx,
            );
            let targets: Vec<_> = options.to_vec();
            let mut choices = vec![Choice::plain(t(cx, k::CHOOSE_TEMPLATE))];
            choices.extend(targets.iter().map(|(_, name)| Choice::plain(name.clone())));
            let selected = verb
                .target_template
                .as_ref()
                .and_then(|tid| targets.iter().position(|(id, _)| id == tid))
                .map_or(0, |ix| ix + 1);
            let entity = cx.entity();
            let change = id.clone();
            let remove = id.clone();
            let select = self
                .select(
                    SharedString::from(format!("k5-action-target-{id}")),
                    choices,
                    selected,
                )
                .on_change(move |ix, _, cx| {
                    entity.update(cx, |this, cx| {
                        if let Some(verb) =
                            this.draft.verbs.iter_mut().find(|verb| verb.id == change)
                        {
                            verb.target_template =
                                ix.checked_sub(1).map(|ix| targets[ix].0.clone());
                        }
                        cx.notify();
                    })
                });
            section = section.child(
                div()
                    .id(SharedString::from(format!("k5-action-{id}")))
                    .role(gpui::Role::Group)
                    .aria_label(verb.name)
                    .flex()
                    .items_center()
                    .gap(px(rail.card_pad_y))
                    .child(name)
                    .child(select)
                    .child(
                        Button::new(
                            SharedString::from(format!("k5-remove-action-{id}")),
                            t(cx, common::DELETE),
                        )
                        .small()
                        .text()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.draft.verbs.retain(|verb| verb.id != remove);
                            cx.notify();
                        })),
                    ),
            );
        }
        section
            .child(
                Button::new("k5-add-action", t(cx, k::ADD_ACTION))
                    .small()
                    .text()
                    .icon(Icon::Plus)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let pos = this
                            .draft
                            .verbs
                            .last()
                            .and_then(|verb| verb.pos.as_deref())
                            .and_then(|p| dr_model::pos::PosKey::parse(p).ok())
                            .map_or_else(dr_model::pos::PosKey::first, |p| p.after());
                        this.draft.verbs.push(TemplateVerb {
                            id: dr_model::id::new_uuid_v7(),
                            name: t(cx, k::NEW_ENTRY).to_string(),
                            description: String::new(),
                            target_template: None,
                            pos: Some(pos.to_string()),
                        });
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}
