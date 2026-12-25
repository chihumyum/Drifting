//! The workbench on a phone (docs/rust-rewrite/phone.md): the preview, and
//! under it the project's conversation with the Agent, with its one
//! composer. A finger lays nothing out by hand, so neither the blocks nor
//! 「长什么样」 is here: the author says what it should be.
//!
//! The module's name waits in an empty composer, where the author sees it
//! and can take it out: it is how the Agent knows which module is meant. A
//! page left with nothing added to it takes it back.

use dr_i18n::keys::module_bench as k;
use dr_model::custom_module::LookSize;
use dr_shell::{
    pages::RunRow,
    strings::{t, tf},
    v3::touch_form::{self as form, Choice, PAGE_PAD},
};
use dr_ui::{
    Theme,
    components::{Button, Segmented, scroll_y},
    fonts::Role,
    sand::{self, Icon},
    style::DrStyled,
    touch,
};
use gpui::{
    App, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px,
};
use std::rc::Rc;

use crate::state::{Bench, Content};

/// The preview while the module fills a page.
const FULL_MIN: f32 = 300.0;
/// The most of the window's room the preview takes: the conversation has the
/// rest, over the keyboard too.
const PREVIEW_PART: f32 = 0.5;

pub struct PhoneBench {
    bench: Entity<Bench>,
    back: RunRow,
    /// What is chosen in the card at the foot.
    choosing: bool,
    /// The module's name was offered to the composer.
    named: bool,
    _bench: Subscription,
}

impl PhoneBench {
    pub fn new(
        bench: Entity<Bench>,
        back: RunRow,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PhoneBench {
        let sub = cx.observe_in(&bench, window, |page, _, window, cx| {
            page.name_it(window, cx);
            cx.notify();
        });
        // Not while the workspace makes the page.
        cx.defer_in(window, |page, window, cx| page.name_it(window, cx));
        PhoneBench {
            bench,
            back,
            choosing: false,
            named: false,
            _bench: sub,
        }
    }

    pub fn bench(&self) -> &Entity<Bench> {
        &self.bench
    }

    /// Puts the module's name in the composer, once, when it is known.
    fn name_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.named {
            return;
        }
        let bench = self.bench.read(cx);
        let Some(name) = bench.name().filter(|n| !n.trim().is_empty()) else {
            return;
        };
        let words = format!("「{}」 ", name.trim());
        let ws = bench.ws.clone();
        self.named = true;
        ws.update(cx, |ws, cx| ws.offer_agent_words(words, window, cx))
            .ok();
    }

    /// The page goes: a name nothing was added to goes with it.
    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.named) {
            return;
        }
        let ws = self.bench.read(cx).ws.clone();
        ws.update(cx, |ws, cx| ws.take_back_agent_words(cx)).ok();
    }

    fn choose(&mut self, on: bool, cx: &mut Context<Self>) {
        self.choosing = on;
        cx.notify();
    }
}

impl Render for PhoneBench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::of(window, cx);
        let (p, s) = (theme.palette, theme.scale);
        let bench = self.bench.read(cx);
        let name = bench.name().unwrap_or_default().to_owned();
        let (size, content, target) = (bench.size, bench.content, bench.target());
        let ws = bench.ws.clone();
        let real = (bench.real.as_ref()).map(|real| tf(cx, k::REAL_OF, &[("name", &real.title)]));

        let copy = self.bench.clone();
        let save_as = div().debug_selector(|| "phone-bench-save-as".into()).child(
            Button::new("phone-bench-save-as", t(cx, k::SAVE_AS))
                .text()
                .on_click(move |_, _, cx| copy.update(cx, |b, cx| b.save_as(cx))),
        );

        let e = self.bench.clone();
        let sizes = Segmented::new(
            "phone-bench-size",
            vec![
                t(cx, k::size::LINE),
                t(cx, k::size::BLOCK),
                t(cx, k::size::FULL),
            ],
            match size {
                LookSize::Line => 0,
                LookSize::Block => 1,
                LookSize::Full => 2,
            },
        )
        .keys(["line", "block", "full"])
        .on_change(move |i, _, cx| {
            let size = [LookSize::Line, LookSize::Block, LookSize::Full][i.min(2)];
            e.update(cx, |b, cx| b.set_size(size, cx));
        });
        // An entry of this book that has the module, when there is one.
        let shown = match (&real, content) {
            (Some(real), Content::Real) => real.clone(),
            _ => t(cx, k::SAMPLE),
        };
        let this = cx.weak_entity();
        let press = real.is_some().then(|| {
            Rc::new(move |_: &mut Window, cx: &mut App| {
                this.update(cx, |page, cx| page.choose(true, cx)).ok();
            }) as RunRow
        });
        let chooses = press.is_some();
        let content_button = form::pressed("phone-bench-content", press, window, cx)
            .debug_selector(|| "phone-bench-content".into())
            .role(gpui::Role::Button)
            .aria_label(shown.clone())
            .min_w_0()
            .h(px(44.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .type_px(s.label, s.line_caption)
            .text_color(p.ink(3).solid())
            .child(div().min_w_0().truncate().child(shown))
            .when(chooses, |el| {
                el.child(sand::icon(Icon::ChevronDown, 14.0, p.ink(4).solid()))
            });
        let bar = div()
            .flex_none()
            .h(px(52.0))
            .px(px(PAGE_PAD))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(div().flex_none().child(sizes))
            .child(content_button);

        let room =
            (f32::from(window.viewport_size().height) - touch::head(cx) - touch::foot(cx)).max(0.0);
        let preview = scroll_y("phone-bench-preview")
            .debug_selector(|| "phone-bench-preview".into())
            .flex_none()
            .max_h(px(room * PREVIEW_PART))
            .px(px(PAGE_PAD))
            .pb(px(PAGE_PAD))
            .when(size == LookSize::Full, |el| {
                el.min_h(px(FULL_MIN.min(room * PREVIEW_PART)))
            })
            .child(crate::page::preview(&self.bench, false, window, cx));

        let agent = ws
            .update(cx, |ws, cx| ws.bench_agent(&target, window, cx))
            .ok()
            .flatten();
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .font_role(Role::Ui)
            .type_px(s.body, s.line_body)
            .text_color(p.ink(1).solid())
            .child(bar)
            .child(preview)
            .child(
                div()
                    .debug_selector(|| "phone-bench-agent".into())
                    .flex_1()
                    .min_h_0()
                    .children(agent),
            );

        let title = name.clone();
        let back = self.back.clone();
        let page = touch::Page::new(
            "phone-bench",
            name,
            form::back_label(cx),
            move |window, cx| back(window, cx),
        )
        .act(save_as)
        .render(body, window, cx);

        let sheet = real.filter(|_| self.choosing).map(|real| {
            let pick = |to: Content| {
                let e = self.bench.clone();
                move |_: &mut Window, cx: &mut App| e.update(cx, |b, cx| b.set_content(to, cx))
            };
            let this = cx.weak_entity();
            let close: touch::Close = Rc::new(move |_, cx| {
                this.update(cx, |page, cx| page.choose(false, cx)).ok();
            });
            let choices = vec![
                Choice::new(
                    Icon::Stitched,
                    t(cx, k::SAMPLE),
                    content != Content::Real,
                    pick(Content::Sample),
                ),
                Choice::new(
                    Icon::FileText,
                    real,
                    content == Content::Real,
                    pick(Content::Real),
                ),
            ];
            form::choices(
                "phone-bench-choice",
                title,
                choices,
                Vec::new(),
                close,
                window,
                cx,
            )
        });
        div()
            .id("phone-bench-root")
            .absolute()
            .inset_0()
            .child(page)
            .children(sheet)
    }
}
