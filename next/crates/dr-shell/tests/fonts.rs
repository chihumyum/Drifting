//! No text in the workspace window is drawn in the system's interface font
//! (r1206, T). GPUI draws text that names no family in `.SystemUIFont` (SF
//! Pro on macOS, Segoe UI on Windows), which the app does not ship: the
//! island card's notes and its 「Relations」 and 「Often together」 rows
//! came out in SF Pro beside its Drifting Sans buttons. The window's root
//! names the interface face (`DrStyled::ui_root`), so such text, a floating
//! card's (`deferred`, `anchored`) included, is drawn in Drifting Sans.
//! A hover card's action rows are too (they were the index face's
//! monospace).
//!
//! The test platform's text system shapes nothing; the one here hands every
//! family its own font id and notes, for every line laid out, which family
//! each run of it was in.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use dr_shell::{
    Services, SettingsFile, ShellInfo, Workspace as Shell,
    v3::{self, Rendered},
    workspace::FillPlace,
};
use dr_ui::{
    components::{CardAction, CardBody},
    sand::Icon,
};
use dr_workspace::Workspace;
use gpui::{
    AppContext as _, Bounds, Context, DevicePixels, Entity, Font, FontId, FontMetrics, FontRun,
    GlyphId, IntoElement, LineLayout, NoopTextSystem, ParentElement as _, Pixels,
    PlatformTextSystem, Render, RenderGlyphParams, Size, Styled as _, TestAppContext,
    TestDispatcher, TextRenderingMode, VisualTestContext, Window, anchored, deferred, div, point,
    px,
};

const SYSTEM_FONT: &str = ".SystemUIFont";

/// The families asked for, by font id, and every (family, text) drawn.
#[derive(Default)]
struct Faces {
    families: Mutex<Vec<String>>,
    drawn: Mutex<BTreeSet<(String, String)>>,
}

impl Faces {
    fn drawn_in(&self, family: &str) -> Vec<String> {
        self.drawn
            .lock()
            .unwrap()
            .iter()
            .filter(|(f, text)| f == family && !text.trim().is_empty())
            .map(|(_, text)| text.clone())
            .collect()
    }
}

struct Recorder {
    noop: NoopTextSystem,
    faces: Arc<Faces>,
}

impl PlatformTextSystem for Recorder {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
        self.noop.add_fonts(fonts)
    }

    fn all_font_names(&self) -> Vec<String> {
        self.noop.all_font_names()
    }

    fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
        let mut families = self.faces.families.lock().unwrap();
        let family = descriptor.family.to_string();
        let index = match families.iter().position(|f| *f == family) {
            Some(index) => index,
            None => {
                families.push(family);
                families.len() - 1
            }
        };
        Ok(FontId(index + 1))
    }

    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.noop.font_metrics(font_id)
    }

    fn typographic_bounds(
        &self,
        font_id: FontId,
        glyph_id: GlyphId,
    ) -> anyhow::Result<Bounds<f32>> {
        self.noop.typographic_bounds(font_id, glyph_id)
    }

    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> anyhow::Result<Size<f32>> {
        self.noop.advance(font_id, glyph_id)
    }

    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.noop.glyph_for_char(font_id, ch)
    }

    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> anyhow::Result<Bounds<DevicePixels>> {
        self.noop.glyph_raster_bounds(params)
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.noop.rasterize_glyph(params, raster_bounds)
    }

    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let families = self.faces.families.lock().unwrap().clone();
        let mut drawn = self.faces.drawn.lock().unwrap();
        let mut start = 0;
        for run in runs {
            let end = (start + run.len).min(text.len());
            let family = families
                .get(run.font_id.0.wrapping_sub(1))
                .cloned()
                .unwrap_or_default();
            if let Some(piece) = text.get(start..end) {
                drawn.insert((family, piece.to_owned()));
            }
            start = end;
        }
        drop(drawn);
        self.noop.layout_line(text, font_size, runs)
    }

    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.noop.recommended_rendering_mode(font_id, font_size)
    }
}

/// Words that name no font, and a floating card over them that names none
/// either (the island card is such a card), with a hover card's action row
/// in it (the board card's Write comment / Open / New … were monospace).
struct Unstyled;

const PLAIN: &str = "Plain words of a part";
const FLOATING: &str = "Words of a floating card";
const ACTION: &str = "An action row";

impl Render for Unstyled {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(PLAIN).child(deferred(
            anchored().position(point(px(40.0), px(40.0))).child(
                div().w(px(248.0)).child(FLOATING).child(
                    CardBody::new("fonts-card", "A card").section(vec![
                        CardAction::new("fonts-card-action", Icon::ArrowIn, ACTION)
                            .into_any_element(),
                    ]),
                ),
            ),
        ))
    }
}

fn seed() -> (tempfile::TempDir, Workspace, String) {
    let dir = tempfile::tempdir().unwrap();
    let store =
        dr_store::Library::open(dir.path(), dr_workspace::library_options("0.2.0-dev")).unwrap();
    let made = dr_testkit::seed::generate_v3(
        dr_testkit::seed::Preset::Tiny,
        dr_testkit::seed::DEFAULT_SEED,
    )
    .unwrap();
    let id = made.books[0].book_id().to_string();
    made.write_to(&store).unwrap();
    store.close().unwrap();
    let ws = Workspace::open_dir(dir.path(), "0.2.0-dev").unwrap();
    (dir, ws, id)
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    lib: &Workspace,
    id: &str,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    cx.executor().allow_parking();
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
                book: Some(id.to_owned()),
                ..Default::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
        dr_shell::strings::Strings::install(dr_i18n::Locale::En, cx);
        for display in ["list", "board", "grid", "island", "compact"] {
            v3::add_level_display(cx, display, move |_, _, cx| {
                Rendered::new(cx.new(|_| Unstyled))
            });
        }
        v3::add_level_settings(cx, |_, _, cx| Rendered::new(cx.new(|_| Unstyled)));
        v3::set_tab_canvas(cx, |_, _, cx| Rendered::new(cx.new(|_| Unstyled)));
    });
    let (view, cx) = cx.add_window_view(Shell::new);
    cx.update(|window, _| window.activate_window());
    (view, cx)
}

fn pump(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
}

fn wait(
    view: &Entity<Shell>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Shell) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        cx.executor().advance_clock(Duration::from_millis(40));
        pump(cx);
        if view.read_with(cx, |ws, _| done(ws)) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn no_text_in_the_window_is_drawn_in_the_system_font() {
    let faces = Arc::new(Faces::default());
    let recorder = Arc::new(Recorder {
        noop: NoopTextSystem::new(),
        faces: faces.clone(),
    });
    let mut cx = TestAppContext::build_with_text_system(TestDispatcher::new(0), None, recorder);
    let (_dir, lib, id) = seed();
    {
        let (view, vcx) = open(&mut cx, &lib, &id);
        wait(&view, vcx, "the book", |ws| ws.book.v3().is_some());
        // The left column draws the part (its compact index unfilled, the
        // board filled).
        view.update_in(vcx, |ws, window, cx| {
            if !ws.left.open {
                ws.toggle_left(window, cx);
            }
        });
        wait(&view, vcx, "the open left column", |ws| {
            ws.v3_sidebar.is_some() && ws.left.shown() >= 1.0
        });
        view.update_in(vcx, |ws, window, cx| {
            ws.enter_fill(FillPlace::Left, window, cx)
        });
        wait(&view, vcx, "the filled left column", |ws| {
            ws.is_filled(FillPlace::Left) && ws.fill_progress(FillPlace::Left) >= 1.0
        });
        view.update_in(vcx, |ws, window, cx| ws.exit_fill(window, cx));
        wait(&view, vcx, "the unfilled left column", |ws| {
            ws.filled().is_none()
        });
        // The shell's own surfaces over the book: the account menu, then
        // Settings.
        vcx.update(|_, cx| {
            view.update(cx, |ws, cx| {
                ws.account_open = true;
                cx.notify();
            })
        });
        pump(vcx);
        vcx.update(|_, cx| {
            view.update(cx, |ws, cx| {
                ws.account_open = false;
                cx.notify();
            })
        });
        view.update_in(vcx, |ws, window, cx| ws.open_settings(window, cx));
        wait(&view, vcx, "Settings", |ws| ws.settings.is_some());
        pump(vcx);

        let sans = faces.drawn_in(dr_ui::fonts::SANS);
        for words in [PLAIN, FLOATING, ACTION] {
            assert!(
                sans.iter().any(|drawn| drawn == words),
                "{words:?} was not drawn in Drifting Sans; drawn in it: {sans:?}"
            );
        }
        let system = faces.drawn_in(SYSTEM_FONT);
        assert!(
            system.is_empty(),
            "drawn in the system's interface font: {system:?}"
        );
    }
    cx.run_until_parked();
    cx.update(|cx| {
        cx.background_executor().forbid_parking();
        cx.quit();
    });
    cx.run_until_parked();
}
