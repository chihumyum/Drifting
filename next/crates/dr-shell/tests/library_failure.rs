//! The page the window shows when the library could not be opened at
//! start-up (`dr_shell::library_failure`), with stand-ins for the bookshelf,
//! the first run, the import's offer, the feedback dialog and the update
//! button:
//!
//! - no bookshelf, no first run, no import offer, whether the first run has
//!   been done or not;
//! - the three lines for each cause (no second line for an unknown cause,
//!   the kept copy for the upgraded library that does not open);
//! - the buttons, in order, each a dr-ui `Button` (a button named by its
//!   words for assistive technology): 「检查更新」 only for a library a newer
//!   version wrote;
//! - 「提交反馈」 opens the feedback dialog with the first line and the code
//!   written in; 「退出 Drifting」 quits through the ordinary quit flow;
//! - a library that opens shows no page;
//! - 「重试升级」 for the two upgrade causes, 「恢复安全副本」
//!   「导出安全副本」 with a checked safety snapshot (2026-12-17): a retry
//!   that fails shows the new failure and 0.1's line, one that opens takes
//!   the library up in this run; the export writes where the dialog says.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use dr_i18n::Locale;
use dr_shell::actions::SendFeedback;
use dr_shell::dialogs::FeedbackOpening;
use dr_shell::library_failure::{
    self as page, Cause, LibraryFailure, PageButton, Recover, Recovery, UpdateButton,
};
use dr_shell::strings::Strings;
use dr_shell::workspace::FIRST_RUN_DONE;
use dr_shell::{Services, Settings, SettingsFile, ShellInfo, Workspace, pages, quit};
use dr_testkit::seed::{self, Preset};
use dr_workspace::Workspace as Library;
use gpui::{
    AppContext as _, Entity, Modifiers, Render, TestAppContext, VisualTestContext, Window, div,
};

const VERSION: &str = "library-failure-test";

struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
        div()
    }
}

fn info() -> ShellInfo {
    ShellInfo {
        app_name: "Drifting Next",
        bundle_id: "cc.drifting.next.dev",
        version: VERSION,
        url_scheme: "drifting-next-dev",
        forced_appearance: None,
    }
}

fn failure(cause: Cause, code: &str) -> LibraryFailure {
    LibraryFailure {
        cause,
        code: code.into(),
        folder: Some(PathBuf::from("/Users/example/Library/Drifting/library")),
        safety_copy: None,
    }
}

/// How often the stand-ins were reached.
#[derive(Default)]
struct Seen {
    shelves: Cell<usize>,
    first_runs: Cell<usize>,
    after_first_run: Cell<usize>,
    updates: Cell<usize>,
    quits: Cell<usize>,
    feedback: RefCell<Vec<FeedbackOpening>>,
}

/// The shell in Simplified Chinese, with `services`, and every stand-in.
fn setup(cx: &mut TestAppContext, services: Services) -> Rc<Seen> {
    cx.executor().allow_parking();
    let seen = Rc::new(Seen::default());
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(info(), services, SettingsFile::in_memory(), cx);
        Strings::install(Locale::ZhCn, cx);
        let s = seen.clone();
        pages::set_shelf(cx, move |_, _, cx| {
            s.shelves.set(s.shelves.get() + 1);
            pages::ShelfPage {
                view: cx.new(|_| Blank).into(),
                bell: None,
            }
        });
        let s = seen.clone();
        pages::set_first_run(cx, move |_, _, cx| {
            s.first_runs.set(s.first_runs.get() + 1);
            pages::FirstRunPage {
                view: cx.new(|_| Blank).into(),
                shows_shelf: Rc::new(|_| false),
            }
        });
        // The import offers itself through this (dr-view-import).
        let s = seen.clone();
        pages::after_first_run(cx, move |_, _| {
            s.after_first_run.set(s.after_first_run.get() + 1)
        });
        let s = seen.clone();
        dr_shell::dialogs::set_feedback(cx, move |opening, _, _, cx| {
            s.feedback.borrow_mut().push(opening);
            cx.new(|_| Blank).into()
        });
        let s = seen.clone();
        page::set_update_button(cx, move |cx| {
            let s = s.clone();
            Some(UpdateButton {
                label: dr_shell::t(cx, dr_i18n::keys::settings::update::CHECK_ACTION),
                busy: false,
                run: Some(Rc::new(move |_| s.updates.set(s.updates.get() + 1))),
            })
        });
        let s = seen.clone();
        quit::before_quit(cx, move |_| s.quits.set(s.quits.get() + 1));
    });
    seen
}

fn open(cx: &mut TestAppContext) -> (Entity<Workspace>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    draw(cx);
    (view, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn click(id: &'static str, cx: &mut VisualTestContext) {
    draw(cx);
    let at = cx.debug_bounds(id).expect(id).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// The words the page shows, in order, as drawn.
fn shown(cx: &mut VisualTestContext) -> Vec<&'static str> {
    [
        "library-failure-heading",
        "library-failure-second",
        "library-failure-what-to-do",
    ]
    .into_iter()
    .filter(|id| cx.debug_bounds(id).is_some())
    .collect()
}

/// The buttons as drawn, left to right, with their words.
fn drawn_buttons(cx: &mut VisualTestContext) -> Vec<(PageButton, String)> {
    let all = [
        PageButton::Update,
        PageButton::Retry,
        PageButton::Restore,
        PageButton::Export,
        PageButton::Reveal,
        PageButton::Feedback,
        PageButton::Quit,
    ];
    let mut out: Vec<_> = all
        .into_iter()
        .filter_map(|b| cx.debug_bounds(b.id()).map(|bounds| (bounds.left(), b)))
        .collect();
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let mut last_top = None;
    for (_, b) in &out {
        // One row: every button on the same line.
        let top = cx.debug_bounds(b.id()).unwrap().top();
        assert_eq!(*last_top.get_or_insert(top), top, "{b:?} is on the row");
    }
    out.into_iter()
        .map(|(_, b)| (b, cx.update(|_, cx| page::button_label(b, cx).to_string())))
        .collect()
}

const HEADING: &str = "没能打开资料库";
const UNCHANGED: &str = "资料库没有改动。";
const KEPT: &str = "升级前的资料库另外存了一份。";

fn expected_lines(cause: Cause) -> (Option<&'static str>, &'static str) {
    match cause {
        Cause::Newer => (
            Some(UNCHANGED),
            "它被更新版本的 Drifting 打开过，请先更新 Drifting。",
        ),
        Cause::Damaged => (
            Some(UNCHANGED),
            "资料库文件已损坏，请提交反馈，先别删这个文件夹。",
        ),
        Cause::Missing => (None, "资料库文件不见了。可以从备份恢复，或另建一份新的。"),
        Cause::UpgradeUnfinished => (
            Some(UNCHANGED),
            "这一版没能把它升级，请先用上一版 Drifting，并提交反馈。",
        ),
        Cause::UpgradedUnopenable => (Some(KEPT), "升级后的资料库打不开，请提交反馈。"),
        Cause::NoPermission => (
            Some(UNCHANGED),
            "Drifting 不能读写这个文件夹，请检查它的权限。",
        ),
        Cause::DiskFull => (
            Some(UNCHANGED),
            "磁盘已满，请腾出一些空间后重新打开 Drifting。",
        ),
        Cause::InUse => (
            Some(UNCHANGED),
            "另一个 Drifting 正开着这份资料库，请先退出它，再重新打开 Drifting。",
        ),
        Cause::Unknown => (None, "请提交反馈。"),
    }
}

/// A phone shows no folder, so a damaged library's line does not ask to keep
/// one; everything else is said in the same words.
#[gpui::test]
fn a_phone_asks_to_keep_no_folder(cx: &mut TestAppContext) {
    setup(cx, Services::default());
    let said = |cx: &mut TestAppContext| {
        cx.update(|cx| Cause::ALL.map(|cause| (cause, page::lines(cause, cx))))
    };
    let window = said(cx);
    cx.update(|cx| dr_ui::touch::set_phone(true, cx));
    for ((cause, on_a_window), (_, on_a_phone)) in window.into_iter().zip(said(cx)) {
        if cause == Cause::Damaged {
            assert_eq!(on_a_phone.what_to_do, "资料库文件已损坏，请提交反馈。");
            assert_eq!(
                on_a_window.what_to_do,
                "资料库文件已损坏，请提交反馈，先别删这个文件夹。"
            );
        } else {
            assert_eq!(on_a_phone, on_a_window, "{cause:?}");
        }
    }
}

#[gpui::test]
fn the_page_replaces_the_bookshelf_for_every_cause_whether_or_not_the_first_run_was_done(
    cx: &mut TestAppContext,
) {
    let seen = setup(
        cx,
        Services {
            library_failure: Some(failure(Cause::Newer, "schema-newer")),
            ..Services::default()
        },
    );
    let mut pages_seen = Vec::new();
    for first_run_done in [false, true] {
        cx.update(|cx| {
            Settings::set_device_memory(cx, FIRST_RUN_DONE, first_run_done.then(|| true.into()))
        });
        for cause in Cause::ALL {
            cx.update(|cx| {
                cx.global_mut::<Services>().library_failure = Some(failure(cause, "a-code"));
            });
            let (view, cx) = open(cx);
            view.read_with(cx, |ws, cx| {
                assert_eq!(ws.library_failure(cx).map(|f| f.cause), Some(cause));
                assert!(!ws.shelf_open, "{cause:?}: no bookshelf");
                assert!(ws.shelf.is_none(), "{cause:?}: no bookshelf made");
                assert!(!ws.sea.first_run_shows(), "{cause:?}: no first run");
                assert!(ws.dialog.is_none(), "{cause:?}: no dialog by itself");
            });

            // The lines.
            let lines = cx.update(|_, cx| page::lines(cause, cx));
            let (second, what_to_do) = expected_lines(cause);
            assert_eq!(lines.heading.as_ref(), HEADING);
            assert_eq!(lines.second.as_ref().map(|s| s.as_ref()), second);
            assert_eq!(lines.what_to_do.as_ref(), what_to_do);
            let drawn = shown(cx);
            if second.is_some() {
                assert_eq!(drawn.len(), 3, "{cause:?}: {drawn:?}");
            } else {
                assert_eq!(
                    drawn,
                    ["library-failure-heading", "library-failure-what-to-do"],
                    "{cause:?}"
                );
            }

            // The buttons, in order, with the existing words.
            let buttons = drawn_buttons(cx);
            let mut expected = vec![
                (PageButton::Reveal, "在访达中打开".to_owned()),
                (PageButton::Feedback, "提交反馈".to_owned()),
                (PageButton::Quit, "退出 Drifting".to_owned()),
            ];
            if cause == Cause::Newer {
                expected.insert(0, (PageButton::Update, "检查更新".to_owned()));
            }
            if cfg!(windows) {
                expected
                    .iter_mut()
                    .find(|(b, _)| *b == PageButton::Reveal)
                    .unwrap()
                    .1 = "在文件资源管理器中打开".to_owned();
            }
            assert_eq!(buttons, expected, "{cause:?}");
            let listed = view.read_with(cx, |ws, cx| {
                page::buttons(&ws.library_failure(cx).unwrap(), cx)
            });
            assert_eq!(
                listed,
                expected.iter().map(|(b, _)| *b).collect::<Vec<_>>(),
                "{cause:?}"
            );
            pages_seen.push((first_run_done, cause, lines, buttons));
        }
    }
    // Nothing of the bookshelf or the first run was ever made, and nothing
    // waiting for a first run's end (the import's offer) ran.
    assert_eq!(seen.shelves.get(), 0);
    assert_eq!(seen.first_runs.get(), 0);
    assert_eq!(seen.after_first_run.get(), 0);
    // The same page with the first run done or not.
    let (before, after) = pages_seen.split_at(Cause::ALL.len());
    for (a, b) in before.iter().zip(after) {
        assert_eq!((a.1, &a.2, &a.3), (b.1, &b.2, &b.3));
    }
}

#[gpui::test]
fn feedback_opens_with_the_first_line_and_the_code_and_quit_quits(cx: &mut TestAppContext) {
    let seen = setup(
        cx,
        Services {
            library_failure: Some(failure(Cause::Newer, "schema-newer")),
            ..Services::default()
        },
    );
    let (view, cx) = open(cx);

    // 检查更新 does what the update service says.
    click(PageButton::Update.id(), cx);
    assert_eq!(seen.updates.get(), 1);

    click(PageButton::Feedback.id(), cx);
    let opened = seen.feedback.borrow().clone();
    assert_eq!(
        opened,
        [FeedbackOpening {
            follow_up: None,
            message: Some("没能打开资料库（schema-newer）".into()),
        }]
    );
    assert!(view.read_with(cx, |ws, _| ws.dialog.is_some()));
    // The dialog over the page; still no bookshelf under it.
    view.read_with(cx, |ws, cx| {
        assert!(!ws.shelf_open);
        assert!(ws.library_failure(cx).is_some());
    });

    // The menu's 提交反馈 opens the same once the dialog is gone.
    view.update(cx, |ws, cx| {
        ws.dialog = None;
        cx.notify();
    });
    draw(cx);
    cx.dispatch_action(SendFeedback);
    cx.run_until_parked();
    assert_eq!(seen.feedback.borrow().len(), 2);
    assert_eq!(seen.feedback.borrow()[1], opened[0]);
    view.update(cx, |ws, cx| {
        ws.dialog = None;
        cx.notify();
    });

    // Settings do not open over the page.
    view.update_in(cx, |ws, window, cx| ws.open_settings(window, cx));
    assert!(view.read_with(cx, |ws, _| ws.settings.is_none()));

    // 退出 Drifting: the ordinary quit flow, its hooks included.
    assert_eq!(seen.quits.get(), 0);
    click(PageButton::Quit.id(), cx);
    assert_eq!(seen.quits.get(), 1);
}

/// The feedback line follows the interface language's brackets.
#[gpui::test]
fn the_feedback_line_is_in_the_interface_language(cx: &mut TestAppContext) {
    setup(cx, Services::default());
    let f = failure(Cause::Damaged, "sqlite:database-corrupt");
    let lines = cx.update(|cx| {
        [Locale::ZhCn, Locale::ZhTw, Locale::En, Locale::Ja].map(|locale| {
            Strings::install(locale, cx);
            page::feedback_message(&f, cx)
        })
    });
    assert_eq!(
        lines,
        [
            "没能打开资料库（sqlite:database-corrupt）",
            "沒能開啟資料庫（sqlite:database-corrupt）",
            "Couldn't open the library (sqlite:database-corrupt)",
            "ライブラリを開けませんでした（sqlite:database-corrupt）",
        ]
    );
}

/// Every word the page shows is there in each of the nine languages, and
/// only English's is English: the lines for each cause, the four buttons
/// (「退出 Drifting」 is the tray menu's words, which had no Portuguese
/// until 2026-11-24) and the feedback line.
#[gpui::test]
fn every_word_on_the_page_is_in_each_of_the_nine_languages(cx: &mut TestAppContext) {
    setup(cx, Services::default());
    let f = failure(Cause::Damaged, "sqlite:database-corrupt");
    let buttons = [
        PageButton::Update,
        PageButton::Retry,
        PageButton::Restore,
        PageButton::Export,
        PageButton::Reveal,
        PageButton::Feedback,
        PageButton::Quit,
    ];
    let by_locale = cx.update(|cx| {
        Locale::ALL.map(|locale| {
            Strings::install(locale, cx);
            let mut words = Vec::new();
            for cause in Cause::ALL {
                let lines = page::lines(cause, cx);
                words.push((format!("{cause:?} heading"), lines.heading.to_string()));
                if let Some(second) = lines.second {
                    words.push((format!("{cause:?} second"), second.to_string()));
                }
                words.push((
                    format!("{cause:?} what to do"),
                    lines.what_to_do.to_string(),
                ));
            }
            for button in buttons {
                let label = page::button_label(button, cx).to_string();
                words.push((format!("{button:?}"), label));
            }
            words.push(("feedback".into(), page::feedback_message(&f, cx)));
            (locale, words)
        })
    });
    let english = &by_locale
        .iter()
        .find(|(locale, _)| *locale == Locale::En)
        .unwrap()
        .1;
    for (locale, words) in &by_locale {
        assert_eq!(words.len(), english.len(), "{locale:?}");
        for ((what, word), (_, in_english)) in words.iter().zip(english) {
            assert!(!word.trim().is_empty(), "{locale:?} {what}: empty");
            if *locale != Locale::En {
                assert_ne!(word, in_english, "{locale:?} {what}: left in English");
            }
        }
    }
    cx.update(|cx| {
        Strings::install(Locale::PtBr, cx);
        assert_eq!(page::button_label(PageButton::Quit, cx), "Sair do Drifting");
    });
}

/// Without a folder to open (no data folder at all) there is no
/// 「在访达中打开」; a build that cannot update has no 「检查更新」.
#[gpui::test]
fn buttons_with_nothing_to_do_are_left_out(cx: &mut TestAppContext) {
    setup(cx, Services::default());
    cx.update(|cx| {
        page::set_update_button(cx, |_| None);
        let mut f = failure(Cause::Newer, "schema-newer");
        f.folder = None;
        assert_eq!(
            page::buttons(&f, cx),
            [PageButton::Feedback, PageButton::Quit]
        );
    });
}

/// A library that opens shows no page, even with a failure left over; once
/// a library is in use the failure is over.
#[gpui::test]
fn a_library_that_opens_shows_no_page(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open_dir(dir.path(), VERSION).unwrap();
    seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
        .unwrap()
        .write_to(lib.library())
        .unwrap();
    let seen = setup(
        cx,
        Services {
            library: Some(lib),
            library_failure: Some(failure(Cause::Damaged, "sqlite:not-a-database")),
            ..Services::default()
        },
    );
    let (view, cx) = open(cx);
    view.read_with(cx, |ws, cx| {
        assert_eq!(ws.library_failure(cx), None);
        assert!(ws.shelf_open, "the bookshelf as always");
    });
    assert!(cx.debug_bounds("library-failure-heading").is_none());
    assert_eq!(seen.shelves.get(), 1);
}

/// A stand-in for the app's recovery: each open answers the next of
/// `answers` (a failure, or a library made in `dir`), and records what it
/// was asked; the export copies a fixed text.
fn stand_in_recovery(
    dir: PathBuf,
    answers: Vec<Option<LibraryFailure>>,
) -> (Recovery, std::sync::Arc<std::sync::Mutex<Vec<Recover>>>) {
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let answers = std::sync::Arc::new(std::sync::Mutex::new(answers));
    let log = asked.clone();
    let recovery = Recovery {
        open: std::sync::Arc::new(move |how| {
            log.lock().unwrap().push(how);
            match answers.lock().unwrap().remove(0) {
                Some(failure) => Err(failure),
                None => Ok(Library::open_dir(&dir, VERSION).unwrap()),
            }
        }),
        export: std::sync::Arc::new(|id, to| {
            std::fs::write(to, format!("safety copy {id}")).map_err(|e| e.to_string())
        }),
        backup: {
            let log = asked.clone();
            std::sync::Arc::new(move |from| {
                log.lock().unwrap().push(Recover::Backup(from.to_owned()));
                Err(page::Refused::Invalid)
            })
        },
    };
    (recovery, asked)
}

/// 「重试升级」 for the two upgrade causes; 「恢复安全副本」「导出安全副本」
/// only with a checked safety snapshot; none of them without the app's
/// recovery; each before 「在访达中打开」.
#[gpui::test]
fn the_recovery_buttons_follow_the_cause_and_the_safety_copy(cx: &mut TestAppContext) {
    setup(cx, Services::default());
    let with_copy = |cause| LibraryFailure {
        safety_copy: Some("0123456789abcdef0123".into()),
        ..failure(cause, "a-code")
    };
    use PageButton::*;
    cx.update(|cx| {
        assert_eq!(
            page::buttons(&with_copy(Cause::UpgradeUnfinished), cx),
            [Reveal, Feedback, Quit],
            "no recovery registered"
        );
    });
    let dir = tempfile::tempdir().unwrap();
    let (recovery, _) = stand_in_recovery(dir.path().to_path_buf(), Vec::new());
    cx.update(|cx| {
        page::set_recovery(cx, recovery);
        for (f, expected) in [
            (
                failure(Cause::UpgradeUnfinished, "migration:migrate"),
                vec![Retry, Reveal, Feedback, Quit],
            ),
            (
                with_copy(Cause::UpgradeUnfinished),
                vec![Retry, Restore, Export, Reveal, Feedback, Quit],
            ),
            (
                with_copy(Cause::UpgradedUnopenable),
                vec![Retry, Restore, Export, Reveal, Feedback, Quit],
            ),
            (
                with_copy(Cause::Unknown),
                vec![Restore, Export, Reveal, Feedback, Quit],
            ),
            (
                failure(Cause::Damaged, "sqlite:database-corrupt"),
                vec![Backup, StartOver, Reveal, Feedback, Quit],
            ),
            (
                failure(Cause::Missing, "library-missing"),
                vec![Backup, StartOver, Reveal, Feedback, Quit],
            ),
            (
                with_copy(Cause::Newer),
                vec![Update, Restore, Export, Reveal, Feedback, Quit],
            ),
        ] {
            assert_eq!(page::buttons(&f, cx), expected, "{:?}", f.cause);
        }
        assert_eq!(page::button_label(Retry, cx), "重试升级");
        assert_eq!(page::button_label(Restore, cx), "恢复安全副本");
        assert_eq!(page::button_label(Export, cx), "导出安全副本");
        assert_eq!(page::button_label(Backup, cx), "从备份恢复");
        assert_eq!(page::button_label(StartOver, cx), "另建新资料库，旧的留着");
        assert_eq!(
            page::export_name("0123456789abcdef0123"),
            "Drifting-database-safety-0123456789abcdef.sqlite"
        );
    });
}

/// A retry that fails again shows that failure and 0.1's line under the
/// buttons; a restore that opens the library takes it up in this run: no
/// page, the bookshelf.
#[gpui::test]
fn a_retry_that_fails_shows_the_new_failure_and_a_restore_that_opens_takes_the_library_up(
    cx: &mut TestAppContext,
) {
    let first = LibraryFailure {
        safety_copy: Some("aaaaaaaaaaaaaaaa1111".into()),
        ..failure(Cause::UpgradeUnfinished, "migration:migrate")
    };
    let second = LibraryFailure {
        safety_copy: Some("bbbbbbbbbbbbbbbb2222".into()),
        ..failure(Cause::UpgradedUnopenable, "migration:reopen")
    };
    let seen = setup(
        cx,
        Services {
            library_failure: Some(first),
            ..Services::default()
        },
    );
    let dir = tempfile::tempdir().unwrap();
    seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
        .unwrap()
        .write_to(Library::open_dir(dir.path(), VERSION).unwrap().library())
        .unwrap();
    let (recovery, asked) =
        stand_in_recovery(dir.path().to_path_buf(), vec![Some(second.clone()), None]);
    cx.update(|cx| page::set_recovery(cx, recovery));
    let (view, cx) = open(cx);
    assert!(cx.debug_bounds("library-failure-said").is_none());

    click(PageButton::Retry.id(), cx);
    draw(cx);
    view.read_with(cx, |ws, cx| {
        assert_eq!(ws.library_failure(cx), Some(second.clone()));
        assert!(!ws.shelf_open);
    });
    let said = cx.update(|_, cx| page::said(cx));
    assert_eq!(said, Some(page::Said::Failed));
    assert!(cx.debug_bounds("library-failure-said").is_some());
    assert_eq!(
        shown(cx),
        [
            "library-failure-heading",
            "library-failure-second",
            "library-failure-what-to-do"
        ]
    );

    click(PageButton::Restore.id(), cx);
    view.read_with(cx, |ws, cx| {
        assert_eq!(ws.library_failure(cx), None);
        assert!(ws.shelf_open, "the bookshelf, in this run");
    });
    assert_eq!(cx.update(|_, cx| page::said(cx)), None);
    assert_eq!(seen.shelves.get(), 1);
    assert!(cx.update(|_, cx| cx.global::<Services>().library.is_some()));
    assert_eq!(
        *asked.lock().unwrap(),
        [
            Recover::Retry,
            Recover::Restore("bbbbbbbbbbbbbbbb2222".into())
        ]
    );
    draw(cx);
    assert!(cx.debug_bounds("library-failure-heading").is_none());
}

/// X-saf2-1: a backup that cannot be used is said on the page of a library
/// that is missing, which stays; 「另建新资料库，旧的留着」 opens a new one
/// in this run.
#[gpui::test]
fn a_missing_library_is_restored_from_a_backup_or_started_over(cx: &mut TestAppContext) {
    let missing = failure(Cause::Missing, "library-missing");
    let seen = setup(
        cx,
        Services {
            library_failure: Some(missing.clone()),
            ..Services::default()
        },
    );
    let dir = tempfile::tempdir().unwrap();
    let (recovery, asked) = stand_in_recovery(dir.path().to_path_buf(), vec![None]);
    cx.update(|cx| page::set_recovery(cx, recovery));
    let (view, cx) = open(cx);
    draw(cx);
    assert_eq!(
        shown(cx),
        ["library-failure-heading", "library-failure-what-to-do"]
    );

    let chosen = PathBuf::from("/Volumes/USB/Drifting-2026-12-01.drifting");
    let how = Recover::Backup(chosen.clone());
    cx.cx.update(|cx| page::recover(how, cx));
    cx.run_until_parked();
    draw(cx);
    view.read_with(cx, |ws, cx| {
        assert_eq!(ws.library_failure(cx), Some(missing.clone()));
        assert!(!ws.shelf_open);
    });
    assert_eq!(
        cx.update(|_, cx| page::said(cx)),
        Some(page::Said::Refused(page::Refused::Invalid))
    );
    assert!(cx.debug_bounds("library-failure-said").is_some());

    click(PageButton::StartOver.id(), cx);
    view.read_with(cx, |ws, cx| {
        assert_eq!(ws.library_failure(cx), None);
        assert!(ws.shelf_open);
    });
    assert_eq!(seen.shelves.get(), 1);
    assert_eq!(
        *asked.lock().unwrap(),
        [Recover::Backup(chosen), Recover::StartOver]
    );
}

/// 「导出安全副本」 offers 0.1's name and writes the copy where the dialog
/// says; 「安全副本已导出。」 under the buttons.
#[gpui::test]
fn the_safety_copy_is_exported_where_the_dialog_says(cx: &mut TestAppContext) {
    setup(
        cx,
        Services {
            library_failure: Some(LibraryFailure {
                safety_copy: Some("cccccccccccccccc3333".into()),
                ..failure(Cause::UpgradedUnopenable, "migration:reopen")
            }),
            ..Services::default()
        },
    );
    let dir = tempfile::tempdir().unwrap();
    let (recovery, asked) = stand_in_recovery(dir.path().to_path_buf(), Vec::new());
    cx.update(|cx| page::set_recovery(cx, recovery));
    let (_view, cx) = open(cx);
    let to = dir.path().join("exported.sqlite");
    let chosen = to.clone();
    click(PageButton::Export.id(), cx);
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert_eq!(
        std::fs::read_to_string(&to).unwrap(),
        "safety copy cccccccccccccccc3333"
    );
    assert_eq!(
        cx.update(|_, cx| page::said(cx)),
        Some(page::Said::Exported)
    );
    assert!(asked.lock().unwrap().is_empty(), "nothing opened");
    draw(cx);
    assert!(cx.debug_bounds("library-failure-said").is_some());
}
