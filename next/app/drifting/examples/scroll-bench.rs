//! Focused large-project scrolling frame-time benchmark across editor, outline,
//! left sidebar, and right sidebar panels on `Preset::Heavy`.
//!
//! ```text
//! cargo run --release --locked -p drifting --example scroll-bench -- --output /tmp/before.json
//! ```
//!
//! r1206 P added the settings page and the filled left column (its board on
//! 「全部」 and on the book Tab, its islands panned and zoomed), and two
//! options:
//!
//! - `--book heavy` (the default, `Preset::Heavy`) or `--book sample` (the
//!   built-in *Pride and Prejudice*, `dr_testkit::samples`);
//! - `--only editor,left,right,settings,board,islands` runs only those
//!   groups (all of them without it).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dr_agent::{
    DriverEvent as E, FinishReason, ModelRoute, Provider, RunConfig, ThinkingLevel,
    driver::scripted::{ScriptedDriver, Step},
};
use dr_agent_providers::{
    Endpoints, HttpClient, ProviderDriver, RetryPolicy, credentials::Credentials,
    oauth::OAuthEndpoints,
};
use dr_model::id::{BookId, ConversationId};
use dr_shell::nav::{Open, Target};
use dr_shell::v3::tab_fill::FillLayout;
use dr_shell::workspace::{FillPlace, RightTab};
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace as ShellWorkspace};
use dr_testkit::evidence::Summary;
use dr_testkit::seed::{self, DEFAULT_SEED, Preset};
use dr_workspace::Workspace as LibraryWorkspace;
use dr_workspace::commands::v3::types::TabMount;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Entity, HeadlessAppContext, Modifiers, MouseMoveEvent,
    PlatformInput, ScrollDelta, ScrollEvent, Window, point, px, size,
};
use serde_json::{Value, json};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const WIN_W: f32 = 1440.0;
const WIN_H: f32 = 900.0;

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn summary(samples: &[f64]) -> Value {
    serde_json::to_value(Summary::of(samples)).expect("summary")
}

fn brief(samples: &[f64]) -> String {
    let s = Summary::of(samples);
    format!("p50={:.3}ms p95={:.3}ms max={:.3}ms", s.p50, s.p95, s.max)
}

#[cfg(target_os = "macos")]
fn thread_cpu_ms() -> f64 {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    ts.tv_sec as f64 * 1000.0 + ts.tv_nsec as f64 / 1e6
}

#[cfg(not(target_os = "macos"))]
fn thread_cpu_ms() -> f64 {
    0.0
}

fn step(what: &str, since: Instant) {
    eprintln!("[{:7.2} s] {what}", since.elapsed().as_secs_f64());
}

struct BenchHarness {
    cx: HeadlessAppContext,
    window: AnyWindowHandle,
    ws: Entity<ShellWorkspace>,
}

impl BenchHarness {
    fn open(lib: LibraryWorkspace, book_id: &str) -> Self {
        let provider = ProviderDriver::with_endpoints(
            HttpClient::new().expect("http client"),
            dr_agent_providers::consent::Consents::everyone(),
            Credentials::new(Arc::new(dr_platform::secrets::SecretStore::in_memory())),
            Endpoints {
                deepseek: "http://127.0.0.1:9/chat/completions".into(),
                anthropic: "http://127.0.0.1:9/messages".into(),
                openai: "http://127.0.0.1:9/responses".into(),
                chatgpt: "http://127.0.0.1:9/responses".into(),
            },
            OAuthEndpoints::at("http://127.0.0.1:9").expect("oauth"),
            RetryPolicy::default(),
        );
        let connection = dr_view_agent::connection::ConnectionService::new(provider);
        let text_system = gpui_platform::current_platform(true).text_system();
        let mut cx = HeadlessAppContext::with_platform(
            text_system,
            Arc::new(dr_ui::Assets::new()),
            gpui_platform::current_headless_renderer,
        );
        cx.allow_parking();
        let book_owned = book_id.to_owned();
        cx.update(|cx| {
            dr_ui::init(cx).expect("bundled fonts initialized");
            let info = ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: Some(dr_ui::Appearance::Light),
            };
            let services = Services {
                library: Some(lib),
                book: Some(book_owned),
                ..Services::default()
            };
            dr_shell::init(info, services, SettingsFile::in_memory(), cx);
            dr_shell::Settings::set_device_memory(
                cx,
                dr_shell::workspace::FIRST_RUN_DONE,
                Some(true.into()),
            );
            dr_view_agent::init_with_service(
                connection,
                Arc::new(ScriptedDriver::new(Vec::new())),
                Arc::new(dr_view_agent::tools::CompanionTools::default()),
                cx,
            );
            dr_view_sea::shell::init(cx);
            dr_view_shelf::init(cx);
            dr_view_home::init(cx);
            dr_view_page::init(cx);
            dr_view_elements::init(cx);
            dr_view_templates::init(cx);
            dr_view_timeline::init(cx);
            dr_view_plot::init(cx);
            dr_view_material::init(cx);
            dr_view_relations::init(cx);
            dr_view_import::init(cx);
            dr_view_transfer::init(cx);
        });

        let mut slot = None;
        let window = cx
            .open_window(size(px(WIN_W), px(WIN_H)), |window, cx| {
                let ws = cx.new(|cx| ShellWorkspace::new(window, cx));
                slot = Some(ws.clone());
                ws
            })
            .expect("open workspace window");
        let handle: AnyWindowHandle = window.into();
        cx.update_window(handle, |_, window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
        .expect("draw first frame");
        Self {
            cx,
            window: handle,
            ws: slot.expect("workspace entity"),
        }
    }

    fn update<R>(
        &mut self,
        f: impl FnOnce(&Entity<ShellWorkspace>, &mut Window, &mut App) -> R,
    ) -> R {
        let ws = self.ws.clone();
        self.cx
            .update_window(self.window, |_, window, cx| f(&ws, window, cx))
            .expect("update workspace window")
    }

    fn draw(&mut self) -> (f64, f64) {
        self.cx.run_until_parked();
        self.frame()
    }

    fn frame(&mut self) -> (f64, f64) {
        self.update(|ws, window, cx| {
            window.simulate_next_frame(cx);
            ws.update(cx, |_, cx| cx.notify());
            let cpu0 = thread_cpu_ms();
            let t0 = Instant::now();
            window.draw(cx).clear(cx);
            (ms(t0.elapsed()), (thread_cpu_ms() - cpu0).max(0.0))
        })
    }

    fn wait_until(
        &mut self,
        label: &str,
        timeout: Duration,
        mut done: impl FnMut(&ShellWorkspace, &App) -> bool,
    ) {
        let deadline = Instant::now() + timeout;
        loop {
            self.cx.run_until_parked();
            let ready = self.update(|ws, window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                done(ws.read(cx), cx)
            });
            if ready {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {label} after {timeout:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn hover_at(&mut self, x: f32, y: f32) {
        self.cx.run_until_parked();
        self.update(|_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: point(px(x), px(y)),
                    pressed_button: None,
                    modifiers: Modifiers::default(),
                }),
                cx,
            );
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
    }

    /// Dispatches a real wheel event at `(at_x, at_y)` and draws the resulting frame.
    /// Measures total thread CPU across dispatch + frame draw (the real jank cost).
    fn wheel_frame(&mut self, at_x: f32, at_y: f32, dx: f32, dy: f32) -> f64 {
        self.wheel_frame_with(at_x, at_y, dx, dy, Modifiers::default())
    }

    /// [`Self::wheel_frame`] with `modifiers` held (⌘ zooms a canvas).
    fn wheel_frame_with(
        &mut self,
        at_x: f32,
        at_y: f32,
        dx: f32,
        dy: f32,
        modifiers: Modifiers,
    ) -> f64 {
        self.cx.run_until_parked();
        self.update(|_, window, cx| {
            let cpu0 = thread_cpu_ms();
            window.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: point(px(at_x), px(at_y)),
                    delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                    modifiers,
                    ..Default::default()
                }),
                cx,
            );
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
            (thread_cpu_ms() - cpu0).max(0.0)
        })
    }

    /// Draws frames for `for_ms`, letting background reads land and
    /// per-frame measuring budgets run out.
    fn settle(&mut self, for_ms: u64) {
        let until = Instant::now() + Duration::from_millis(for_ms);
        while Instant::now() < until {
            self.draw();
            std::thread::sleep(Duration::from_millis(16));
        }
    }

    /// `events` wheel frames one way, then as many back.
    fn wheel_there_and_back(
        &mut self,
        at: (f32, f32),
        by: (f32, f32),
        events: usize,
        modifiers: Modifiers,
    ) -> Vec<f64> {
        let mut out = Vec::with_capacity(events * 2);
        for sign in [1.0, -1.0] {
            for _ in 0..events {
                out.push(self.wheel_frame_with(at.0, at.1, sign * by.0, sign * by.1, modifiers));
            }
        }
        out
    }

    /// Selects the left column's Tab `pick` finds, fills the column with it
    /// as `layout`, and lets the fill settle.
    fn fill_left_with(
        &mut self,
        layout: FillLayout,
        pick: impl Fn(&dr_shell::v3::sidebar::Sidebar, &ShellWorkspace, &App) -> Option<String>,
    ) -> bool {
        let found = self.update(|ws, window, cx| {
            if ws.read(cx).is_filled(FillPlace::Left) {
                ws.update(cx, |ws, cx| ws.exit_fill(window, cx));
            }
            if !ws.read(cx).left.open {
                ws.update(cx, |ws, cx| ws.toggle_left(window, cx));
            }
            let sb = ws.read(cx).v3_sidebar.clone()?;
            let tab = pick(sb.read(cx), ws.read(cx), cx)?;
            sb.update(cx, |sb, cx| sb.select(&tab, cx));
            Some(sb)
        });
        let Some(sb) = found else {
            return false;
        };
        self.settle(300);
        self.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| ws.enter_fill(FillPlace::Left, window, cx));
        });
        self.settle(300);
        self.update(|_, _, cx| sb.update(cx, |sb, cx| sb.choose_fill_layout(layout, cx)));
        // Card previews are read off the UI thread and measured a budget
        // a frame; islands lay out once. Let it all land.
        self.settle(3000);
        true
    }

    fn open_target_and_wait(&mut self, target: Target, how: Open) {
        let key = target.key();
        let t_clone = target.clone();
        let owner = self.ws.entity_id();
        self.update(|ws, _, cx| {
            ws.update(cx, |ws, cx| ws.open(t_clone, how, cx));
        });
        self.wait_until(&format!("open {key}"), Duration::from_secs(30), |ws, cx| {
            let Some(page) = ws.editors.get(&key) else {
                return false;
            };
            let (ready, loading, failed) = ws.page_status(owner, &key, page, cx);
            assert!(!failed, "target {key} failed to open");
            ready && !loading && page.view.is_some()
        });
        self.draw();
    }
}

fn seed_long_conversation(ws: &LibraryWorkspace, book_id: &str, turns: usize) -> ConversationId {
    let conv_id = ConversationId::new_v7();
    let book: BookId = book_id.parse().expect("book id");
    let mut scripts = Vec::with_capacity(turns);
    let reply_body = "下面结合当前大项目里的章节结构与人物脉络，给出逐段梳理：\n\n\
        1. **主线推进**：本章中段转折与前后伏笔保持一致，节奏可以进一步收紧。\n\
        2. **人物状态**：主要角色在连续场景中的情绪落差较明显，建议在对话间补充动作细节。\n\
        3. **结构照应**：与前面章节的线索遥相呼应，适合在章末留出悬念钩子。\n\n\
        - 检查段落节奏与对话密度\n\
        - 核对关键地点与时间跨度\n\
        - 保留留白以衔接下一章开场";
    for i in 0..turns {
        scripts.push(vec![
            Step::Event(E::TextDelta {
                index: 0,
                text: format!("第 {} 轮分析：\n\n{}", i + 1, reply_body),
            }),
            Step::Event(E::Finish(FinishReason::Complete)),
        ]);
    }
    let runtime = dr_agent::Runtime::new(
        ws.clone(),
        Arc::new(ScriptedDriver::new(scripts)),
        Arc::new(dr_view_agent::tools::CompanionTools::default()),
        dr_agent::Options {
            stream_flush: Duration::ZERO,
            ..Default::default()
        },
    )
    .expect("create runtime");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    rt.block_on(async {
        for i in 0..turns {
            let run = runtime
                .start(dr_agent::Start {
                    skills: Vec::new(),
                    config: RunConfig {
                        route: ModelRoute {
                            provider: Provider::Deepseek,
                            model: "deepseek-chat".into(),
                            thinking: ThinkingLevel::Off,
                            local: None,
                        },
                        capabilities: None,
                        system_prompt: String::new(),
                        max_output_tokens: Some(512),
                        max_model_rounds: None,
                        web_search: false,
                        read_only_tools: false,
                    },
                    book: book.clone(),
                    conversation: conv_id.clone(),
                    input: format!("请帮我复盘第 {} 处的章节节奏、伏笔照应与人物细节。", i + 1),
                })
                .expect("start scripted turn");
            run.finish().await.expect("finish scripted turn");
        }
    });
    conv_id
}

fn main() {
    let since = Instant::now();
    let mut output_path: Option<PathBuf> = None;
    let mut sample = false;
    let mut only: Option<BTreeSet<String>> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--output" {
            output_path = Some(PathBuf::from(args.next().expect("--output <path>")));
        } else if arg == "--book" {
            sample = match args.next().as_deref() {
                Some("sample") => true,
                Some("heavy") => false,
                other => panic!("--book heavy|sample, not {other:?}"),
            };
        } else if arg == "--only" {
            let list = args.next().expect("--only <group,group>");
            only = Some(list.split(',').map(str::to_owned).collect());
        }
    }
    let wants = |group: &str| only.as_ref().is_none_or(|o| o.contains(group));

    let tmp = tempfile::tempdir().expect("tempdir");
    let lib_dir = tmp.path().join("heavy-scroll-lib");
    let seeded = if sample {
        step("writing the built-in Pride and Prejudice...", since);
        seed::SeededV3 {
            preset: Preset::Lite,
            seed: DEFAULT_SEED,
            books: vec![dr_testkit::samples::pride_and_prejudice_v3().expect("sample book")],
        }
    } else {
        step("generating Preset::Heavy seed...", since);
        seed::generate_v3(Preset::Heavy, DEFAULT_SEED).expect("generate heavy seed")
    };
    let book_id = seeded.books[0].book_id().to_string();
    let lib = dr_store::Library::open(&lib_dir, dr_workspace::library_options("scroll-bench"))
        .expect("open library");
    seeded.write_to(&lib).expect("write heavy seed");
    lib.rebuild_stale_indexes().expect("build derived indexes");
    lib.close().expect("close seeded library");

    let ws = LibraryWorkspace::open_dir(&lib_dir, "scroll-bench").expect("open workspace");
    step("seeding 25-turn Agent conversation...", since);
    let conv_id = seed_long_conversation(&ws, &book_id, 25);
    ws.shutdown().expect("shutdown seeding workspace");

    let app_lib = LibraryWorkspace::open_dir(&lib_dir, "scroll-bench").expect("reopen workspace");
    let mut h = BenchHarness::open(app_lib.clone(), &book_id);
    h.wait_until("book loaded", Duration::from_secs(30), |ws, _| {
        !ws.book_id.is_empty() && ws.book.v3().is_some()
    });
    h.draw();

    let (chapter_ids, manuscript_level_id, elements_level_id) = h.update(|ws, _, cx| {
        let ws_ref = ws.read(cx);
        let v3 = ws_ref.book.v3().expect("v3 book");
        let ms_level = v3
            .levels
            .keys()
            .find(|id| v3.entry(id).and_then(|e| e.template.as_deref()) == Some("tpl-manuscript"))
            .or_else(|| v3.roots.first())
            .expect("book root level")
            .clone();
        let elem_level = v3
            .roots
            .iter()
            .find(|r| *r != &ms_level)
            .cloned()
            .unwrap_or_else(|| ms_level.clone());
        let mut seen = BTreeSet::new();
        let chapters: Vec<String> = v3
            .manuscript
            .iter()
            .filter(|m| seen.insert(m.entry.clone()))
            .map(|m| m.entry.clone())
            .collect();
        (chapters, ms_level, elem_level)
    });

    // Find the longest chapter (~22k chars).
    let (longest_id, longest_chars) = {
        let mut best = (chapter_ids[0].clone(), 0usize);
        for cid in &chapter_ids {
            let doc_id = format!("body:{cid}/mod-prose");
            let chars = app_lib
                .library()
                .doc_stats(&doc_id)
                .ok()
                .flatten()
                .map(|s| s.chars as usize)
                .unwrap_or(0);
            if chars > best.1 {
                best = (cid.clone(), chars);
            }
        }
        best
    };

    // Ensure both sidebars closed for clean editor + outline rail measurement.
    h.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            if ws.left.open {
                ws.toggle_left(window, cx);
            }
            if ws.right.open {
                ws.toggle_right(window, cx);
            }
        });
    });
    std::thread::sleep(Duration::from_millis(220));
    h.draw();

    // 1. EntryPage long chapter scroll (cold pass + warm pass) with outline rail visible.
    let long_target = Target::Entry {
        id: longest_id.parse().expect("entry id"),
        module: None,
    };
    h.open_target_and_wait(long_target.clone(), Open::KEEP);
    let mut report = serde_json::Map::new();
    if wants("editor") {
        h.hover_at(720.0, 450.0);
        let mut entry_cold = Vec::with_capacity(60);
        for _ in 0..60 {
            entry_cold.push(h.wheel_frame(720.0, 450.0, 0.0, -240.0));
        }
        let mut entry_warm = Vec::with_capacity(60);
        for i in 0..60 {
            let dy = if i < 30 { 240.0 } else { -240.0 };
            entry_warm.push(h.wheel_frame(720.0, 450.0, 0.0, dy));
        }
        step(
            &format!(
                "1. editor_entry_page ({longest_chars} chars): cold p50={:.3}ms p95={:.3}ms max={:.3}ms | warm p50={:.3}ms p95={:.3}ms max={:.3}ms",
                Summary::of(&entry_cold).p50,
                Summary::of(&entry_cold).p95,
                Summary::of(&entry_cold).max,
                Summary::of(&entry_warm).p50,
                Summary::of(&entry_warm).p95,
                Summary::of(&entry_warm).max,
            ),
            since,
        );

        // 2. Whole Book scroll (100 chapters, 2,600+ outline headings) + outline rail scroll.
        let book_target = Target::Book(manuscript_level_id.parse().expect("ms level id"));
        h.open_target_and_wait(book_target.clone(), Open::KEEP);
        h.hover_at(720.0, 450.0);
        let mut wb_scroll = Vec::with_capacity(80);
        for _ in 0..80 {
            wb_scroll.push(h.wheel_frame(720.0, 450.0, 0.0, -320.0));
        }
        // Outline rail sits on the left edge of the center stage (x ≈ 60).
        h.hover_at(60.0, 450.0);
        let mut outline_scroll = Vec::with_capacity(40);
        for i in 0..40 {
            let dy = if i < 20 { -180.0 } else { 180.0 };
            outline_scroll.push(h.wheel_frame(60.0, 450.0, 0.0, dy));
        }
        step(
            &format!(
                "2. whole_book: p50={:.3}ms p95={:.3}ms max={:.3}ms | outline_rail: p50={:.3}ms p95={:.3}ms max={:.3}ms",
                Summary::of(&wb_scroll).p50,
                Summary::of(&wb_scroll).p95,
                Summary::of(&wb_scroll).max,
                Summary::of(&outline_scroll).p50,
                Summary::of(&outline_scroll).p95,
                Summary::of(&outline_scroll).max,
            ),
            since,
        );

        // Close Whole Book so sidebar tests isolate sidebar cost on top of normal chapter page.
        h.update(|ws, _, cx| {
            let k = book_target.clone();
            let long_t = long_target.clone();
            ws.update(cx, |ws, cx| {
                ws.nav.forget(&k);
                ws.editors.remove(&k.key());
                ws.open(long_t, Open::KEEP, cx);
            });
        });
        h.draw();
        report.insert(
            "editor_entry_page_cold_scroll_ms".into(),
            summary(&entry_cold),
        );
        report.insert(
            "editor_entry_page_warm_scroll_ms".into(),
            summary(&entry_warm),
        );
        report.insert("editor_whole_book_scroll_ms".into(), summary(&wb_scroll));
        report.insert("outline_rail_scroll_ms".into(), summary(&outline_scroll));
    }

    // 3. Left sidebar: Book tab (`book_list`) and Elements tab (`LevelDisplay`).
    if wants("left") {
        h.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| {
                if !ws.left.open {
                    ws.toggle_left(window, cx);
                }
            });
        });
        std::thread::sleep(Duration::from_millis(220));
        h.draw();

        let book_tab_id: Option<String> = h.update(|ws, _, cx| {
            let sb = ws.read(cx).v3_sidebar.clone()?;
            let state = sb.read(cx).state(cx);
            state["tabs"].as_array()?.iter().find_map(|tab| {
                if tab["mount"] == json!("book") || tab["mount"]["kind"] == json!("book") {
                    tab["id"].as_str().map(str::to_owned)
                } else {
                    None
                }
            })
        });
        if let Some(tid) = book_tab_id {
            h.update(|ws, _, cx| {
                if let Some(sb) = ws.read(cx).v3_sidebar.clone() {
                    sb.update(cx, |sb, cx| sb.select(&tid, cx));
                }
            });
            h.draw();
        }
        h.hover_at(140.0, 420.0);
        let mut left_book_scroll = Vec::with_capacity(50);
        for i in 0..50 {
            let dy = if i < 25 { -180.0 } else { 180.0 };
            left_book_scroll.push(h.wheel_frame(140.0, 420.0, 0.0, dy));
        }

        h.update(|ws, _, cx| {
            if let Some(sb) = ws.read(cx).v3_sidebar.clone() {
                sb.update(cx, |sb, cx| sb.select(&elements_level_id, cx));
            }
        });
        h.draw();
        h.hover_at(140.0, 420.0);
        let mut left_level_scroll = Vec::with_capacity(50);
        for i in 0..50 {
            let dy = if i < 25 { -180.0 } else { 180.0 };
            left_level_scroll.push(h.wheel_frame(140.0, 420.0, 0.0, dy));
        }
        step(
            &format!(
                "3. left_sidebar: book_list p50={:.3}ms p95={:.3}ms max={:.3}ms | level_list p50={:.3}ms p95={:.3}ms max={:.3}ms",
                Summary::of(&left_book_scroll).p50,
                Summary::of(&left_book_scroll).p95,
                Summary::of(&left_book_scroll).max,
                Summary::of(&left_level_scroll).p50,
                Summary::of(&left_level_scroll).p95,
                Summary::of(&left_level_scroll).max,
            ),
            since,
        );
        report.insert(
            "left_sidebar_book_list_scroll_ms".into(),
            summary(&left_book_scroll),
        );
        report.insert(
            "left_sidebar_level_list_scroll_ms".into(),
            summary(&left_level_scroll),
        );
    }

    // 4. Right sidebar: Review (200 items), Relations (400 items), Agent (50 messages).
    if wants("right") {
        h.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| {
                if !ws.right.open {
                    ws.toggle_right(window, cx);
                }
                ws.right.panes.reveal(RightTab::Review);
                cx.notify();
            });
        });
        std::thread::sleep(Duration::from_millis(260));
        for _ in 0..10 {
            h.draw();
            std::thread::sleep(Duration::from_millis(20));
        }
        h.hover_at(1300.0, 420.0);
        let mut right_review_scroll = Vec::with_capacity(50);
        for i in 0..50 {
            let dy = if i < 25 { -240.0 } else { 240.0 };
            right_review_scroll.push(h.wheel_frame(1300.0, 420.0, 0.0, dy));
        }

        h.update(|ws, _, cx| {
            ws.update(cx, |ws, cx| {
                ws.right.panes.reveal(RightTab::Relations);
                cx.notify();
            });
        });
        for _ in 0..12 {
            h.draw();
            std::thread::sleep(Duration::from_millis(20));
        }
        h.hover_at(1300.0, 420.0);
        let mut right_relations_scroll = Vec::with_capacity(50);
        for i in 0..50 {
            let dy = if i < 25 { -240.0 } else { 240.0 };
            right_relations_scroll.push(h.wheel_frame(1300.0, 420.0, 0.0, dy));
        }

        h.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.reveal_companion(window, cx);
            });
        });
        for _ in 0..8 {
            h.draw();
            std::thread::sleep(Duration::from_millis(15));
        }
        let conv_clone = conv_id.clone();
        h.update(|_, _, cx| {
            for panel in dr_view_agent::panels(cx) {
                panel.update(cx, |p, cx| p.select_conversation(conv_clone.clone(), cx));
            }
        });
        for _ in 0..12 {
            h.draw();
            std::thread::sleep(Duration::from_millis(20));
        }
        h.hover_at(1300.0, 420.0);
        let mut right_agent_scroll = Vec::with_capacity(50);
        for i in 0..50 {
            let dy = if i < 25 { 240.0 } else { -240.0 };
            right_agent_scroll.push(h.wheel_frame(1300.0, 420.0, 0.0, dy));
        }
        step(
            &format!(
                "4. right_sidebar: review p50={:.3}ms p95={:.3}ms max={:.3}ms | relations p50={:.3}ms p95={:.3}ms max={:.3}ms | agent p50={:.3}ms p95={:.3}ms max={:.3}ms",
                Summary::of(&right_review_scroll).p50,
                Summary::of(&right_review_scroll).p95,
                Summary::of(&right_review_scroll).max,
                Summary::of(&right_relations_scroll).p50,
                Summary::of(&right_relations_scroll).p95,
                Summary::of(&right_relations_scroll).max,
                Summary::of(&right_agent_scroll).p50,
                Summary::of(&right_agent_scroll).p95,
                Summary::of(&right_agent_scroll).max,
            ),
            since,
        );

        report.insert(
            "right_sidebar_review_scroll_ms".into(),
            summary(&right_review_scroll),
        );
        report.insert(
            "right_sidebar_relations_scroll_ms".into(),
            summary(&right_relations_scroll),
        );
        report.insert(
            "right_sidebar_agent_scroll_ms".into(),
            summary(&right_agent_scroll),
        );
        h.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| {
                if ws.right.open {
                    ws.toggle_right(window, cx);
                }
            });
        });
        h.settle(300);
    }

    // 5. The settings page over the chapter, the left column open (r1206 P).
    if wants("settings") {
        h.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| {
                if !ws.left.open {
                    ws.toggle_left(window, cx);
                }
                ws.open_settings(window, cx);
            });
        });
        h.settle(800);
        h.hover_at(900.0, 450.0);
        let settings =
            h.wheel_there_and_back((900.0, 450.0), (0.0, -56.0), 40, Modifiers::default());
        step(&format!("5. settings: {}", brief(&settings)), since);
        report.insert("settings_scroll_ms".into(), summary(&settings));
        h.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| {
                ws.settings = None;
                let _ = window;
                cx.notify();
            });
        });
        h.settle(300);
    }

    // 6. The filled left column's board: 「全部」, then the book Tab (r1206 P).
    if wants("board") {
        let root = |sb: &dr_shell::v3::sidebar::Sidebar, _: &ShellWorkspace, _: &App| {
            sb.tabs()
                .into_iter()
                .find(|t| t.mount == TabMount::Root)
                .map(|t| t.id)
        };
        if h.fill_left_with(FillLayout::Board, root) {
            h.hover_at(400.0, 450.0);
            let all =
                h.wheel_there_and_back((400.0, 450.0), (0.0, -56.0), 40, Modifiers::default());
            step(&format!("6a. board (全部): {}", brief(&all)), since);
            report.insert("fill_board_all_scroll_ms".into(), summary(&all));
        }
        let book = |sb: &dr_shell::v3::sidebar::Sidebar, _: &ShellWorkspace, _: &App| {
            sb.tabs()
                .into_iter()
                .find(|t| t.mount == TabMount::Book)
                .map(|t| t.id)
        };
        if h.fill_left_with(FillLayout::Board, book) {
            h.hover_at(400.0, 450.0);
            let manuscript =
                h.wheel_there_and_back((400.0, 450.0), (0.0, -56.0), 40, Modifiers::default());
            step(
                &format!("6b. board (book Tab): {}", brief(&manuscript)),
                since,
            );
            report.insert("fill_board_book_scroll_ms".into(), summary(&manuscript));
        }
    }

    // 7. The filled left column's islands, panned and zoomed (r1206 P).
    if wants("islands") {
        let isles = |sb: &dr_shell::v3::sidebar::Sidebar, ws: &ShellWorkspace, _: &App| {
            let v = ws.book.v3()?;
            sb.tabs()
                .into_iter()
                .find(|t| match &t.mount {
                    TabMount::Entry { entry } => v
                        .levels
                        .get(entry)
                        .is_some_and(|l| l.settings.display == "island"),
                    _ => false,
                })
                .map(|t| t.id)
        };
        if h.fill_left_with(FillLayout::Island, isles) {
            h.hover_at(600.0, 450.0);
            let pan =
                h.wheel_there_and_back((600.0, 450.0), (-16.0, -24.0), 40, Modifiers::default());
            let zoom =
                h.wheel_there_and_back((600.0, 450.0), (0.0, -12.0), 30, Modifiers::command());
            step(
                &format!("7. islands: pan {} | zoom {}", brief(&pan), brief(&zoom)),
                since,
            );
            report.insert("fill_islands_pan_ms".into(), summary(&pan));
            report.insert("fill_islands_zoom_ms".into(), summary(&zoom));
        }
        h.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| ws.exit_fill(window, cx));
        });
    }

    let report = Value::Object(report);

    if let Some(path) = output_path {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        std::fs::write(&path, serde_json::to_string_pretty(&report).unwrap()).expect("write json");
        step(&format!("wrote {}", path.display()), since);
    } else {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }
}
