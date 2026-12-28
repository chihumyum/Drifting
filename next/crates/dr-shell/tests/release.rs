//! Shared library/quit admission and asynchronous shutdown, with the real F3
//! library and injectable services. Authored data comes from the tiny seed.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

use dr_shell::{Services, SettingsFile, ShellInfo, library, quit, release};
use dr_testkit::seed::{self, Preset};
use dr_workspace::{Actor, Workspace};
use futures::{FutureExt, channel::oneshot};
use gpui::{AppContext as _, TestAppContext};
use serde_json::json;

const VERSION: &str = "m31-release-test";

fn setup(cx: &mut TestAppContext) -> tempfile::TempDir {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open_dir(dir.path(), VERSION).unwrap();
    seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
        .unwrap()
        .write_to(ws.library())
        .unwrap();
    cx.update(|cx| {
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(ws),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    dir
}

fn root(cx: &gpui::App) -> PathBuf {
    cx.global::<Services>()
        .library
        .as_ref()
        .unwrap()
        .library()
        .paths()
        .root
        .clone()
}

fn usable(cx: &gpui::App) {
    let ws = cx.global::<Services>().library.as_ref().unwrap();
    let books = ws.call(&Actor::User, "book.list", json!({})).unwrap();
    let book = &books["output"][0];
    assert!(book["id"].is_string());
    // A failed release leaves commands usable too, not only cached views.
    ws.call(
        &Actor::User,
        "book.update",
        json!({"book":book["id"],"summary":book["name"]}),
    )
    .unwrap();
}

fn wait(cx: &mut TestAppContext, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "release did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn close(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if let Some(ws) = cx.global::<Services>().library.as_ref() {
            ws.close();
        }
    });
}

#[gpui::test]
fn failed_preparation_waits_for_every_service_and_keeps_the_original_library(
    cx: &mut TestAppContext,
) {
    let dir = setup(cx);
    let order = Rc::new(RefCell::new(Vec::new()));
    let (release_waiter, waiter) = oneshot::channel();
    let mut waiter = Some(waiter);
    let first = order.clone();
    let second = order.clone();
    let resumed = order.clone();
    let completed = Rc::new(RefCell::new(None));
    let result = completed.clone();
    let job_calls = Arc::new(AtomicUsize::new(0));
    let job = job_calls.clone();
    let rejected = Rc::new(RefCell::new(None));
    let duplicate = rejected.clone();
    cx.update(|cx| {
        release::before_release(cx, move |_| {
            first.borrow_mut().push("freeze first");
            async { Err("prepare failed".into()) }.boxed_local()
        });
        release::before_release(cx, move |_| {
            second.borrow_mut().push("freeze second");
            let waiter = waiter.take().unwrap();
            async move { waiter.await.unwrap() }.boxed_local()
        });
        release::after_release(cx, move |cx| {
            assert!(!release::is_releasing(cx));
            usable(cx);
            resumed.borrow_mut().push("resume");
        });
        library::replace(
            cx,
            move |_, _| {
                job.fetch_add(1, Ordering::SeqCst);
                unreachable!("failed preparation cannot run the disk job")
            },
            move |outcome, _| {
                *result.borrow_mut() = Some(outcome);
            },
        );
        // Freeze happens before the current dispatch ends.
        assert!(release::is_releasing(cx));
        assert_eq!(*order.borrow(), ["freeze first", "freeze second"]);
        library::replace(
            cx,
            |_, _| unreachable!("duplicate job"),
            move |outcome, _| {
                *duplicate.borrow_mut() = Some(outcome);
            },
        );
    });
    cx.run_until_parked();
    assert!(
        completed.borrow().is_none(),
        "first error must not detach the other service"
    );
    assert!(rejected.borrow().as_ref().unwrap().is_err());
    assert_eq!(job_calls.load(Ordering::SeqCst), 0);
    cx.update(|cx| {
        assert!(release::is_releasing(cx));
        assert_eq!(root(cx), dir.path());
        usable(cx);
    });
    release_waiter.send(Ok(())).unwrap();
    wait(cx, || completed.borrow().is_some());
    assert_eq!(
        completed.borrow().as_ref().unwrap(),
        &Err("prepare failed".into())
    );
    assert_eq!(*order.borrow(), ["freeze first", "freeze second", "resume"]);
    cx.update(|cx| {
        assert!(!release::is_releasing(cx));
        assert_eq!(root(cx), dir.path());
        usable(cx);
    });
    close(cx);
}

/// X-upd-2: a ⌘Q while the library is being replaced quits once it is
/// (here: once it turned out it could not be).
#[gpui::test]
fn a_quit_asked_while_the_library_is_replaced_follows_it(cx: &mut TestAppContext) {
    let _dir = setup(cx);
    let quits = Rc::new(Cell::new(0));
    let (hook, before) = (quits.clone(), quits.clone());
    let done = Rc::new(Cell::new(false));
    let finished = done.clone();
    cx.update(|cx| {
        quit::before_quit(cx, move |_| hook.set(hook.get() + 1));
        library::replace(
            cx,
            |_, _| Err("nothing to change".into()),
            move |outcome, _| {
                assert!(outcome.is_err());
                assert_eq!(before.get(), 0, "the replacement ends first");
                finished.set(true);
            },
        );
        quit::request(cx);
        quit::request(cx);
    });
    wait(cx, || quits.get() > 0);
    cx.run_until_parked();
    assert!(done.get());
    assert_eq!(quits.get(), 1);
    close(cx);
}

#[gpui::test]
fn quitting_waits_without_blocking_ui_and_does_not_resume_after_success(cx: &mut TestAppContext) {
    let _dir = setup(cx);
    let (finish, waiting) = oneshot::channel();
    let mut waiting = Some(waiting);
    let starts = Rc::new(Cell::new(0));
    let frozen = starts.clone();
    let hooks = Rc::new(Cell::new(0));
    let quit_hook = hooks.clone();
    let resumes = Rc::new(Cell::new(0));
    let resumed = resumes.clone();
    let tick = Rc::new(Cell::new(false));
    let ticked = tick.clone();
    let rejected = Rc::new(Cell::new(false));
    let duplicate = rejected.clone();
    cx.update(|cx| {
        release::before_release(cx, move |_| {
            frozen.set(frozen.get() + 1);
            let waiting = waiting.take().unwrap();
            async move { waiting.await.unwrap() }.boxed_local()
        });
        release::after_release(cx, move |_| resumed.set(resumed.get() + 1));
        quit::before_quit(cx, move |cx| {
            assert!(release::is_releasing(cx));
            assert!(cx.global::<Services>().library.is_some());
            quit_hook.set(quit_hook.get() + 1);
        });
        quit::request(cx);
        quit::request(cx);
        library::replace(
            cx,
            |_, _| unreachable!("replacement during quit"),
            move |outcome, _| {
                duplicate.set(outcome.is_err());
            },
        );
        assert!(release::is_releasing(cx));
        assert_eq!(starts.get(), 1);
        cx.spawn(async move |_| ticked.set(true)).detach();
    });
    cx.run_until_parked();
    assert!(
        tick.get(),
        "another foreground task runs while shutdown waits"
    );
    assert!(rejected.get());
    assert_eq!(hooks.get(), 0);
    assert_eq!(resumes.get(), 0);
    finish.send(Ok(())).unwrap();
    wait(cx, || hooks.get() == 1);
    assert_eq!(resumes.get(), 0);
    cx.update(|cx| {
        assert!(release::is_releasing(cx));
        quit::request(cx);
    });
    cx.run_until_parked();
    assert_eq!(starts.get(), 1);
    assert_eq!(hooks.get(), 1);
    close(cx);
}

#[gpui::test]
fn failed_quit_resumes_the_service_and_allows_a_later_request(cx: &mut TestAppContext) {
    let _dir = setup(cx);
    let attempts = Rc::new(Cell::new(0));
    let prepare = attempts.clone();
    let resumed = Rc::new(Cell::new(0));
    let resume = resumed.clone();
    let quit_calls = Rc::new(Cell::new(0));
    let hook = quit_calls.clone();
    cx.update(|cx| {
        release::before_release(cx, move |_| {
            prepare.set(prepare.get() + 1);
            let first = prepare.get() == 1;
            async move {
                if first {
                    Err("prepare failed".into())
                } else {
                    Ok(())
                }
            }
            .boxed_local()
        });
        release::after_release(cx, move |cx| {
            assert!(!release::is_releasing(cx));
            usable(cx);
            resume.set(resume.get() + 1);
        });
        quit::before_quit(cx, move |_| hook.set(hook.get() + 1));
        quit::request(cx);
    });
    wait(cx, || resumed.get() == 1);
    assert_eq!(quit_calls.get(), 0);
    cx.update(|cx| {
        assert!(!release::is_releasing(cx));
        usable(cx);
        quit::request(cx);
    });
    wait(cx, || quit_calls.get() == 1);
    assert_eq!(attempts.get(), 2);
    assert_eq!(resumed.get(), 1);
    close(cx);
}

/// WIN-036, WIN-037, SAF-016: a quit that takes long says so, and one that a
/// full disk stops says why in the author's language, in a window opened for
/// it when there is none.
#[gpui::test]
fn a_slow_quit_and_a_stopped_one_are_told(cx: &mut TestAppContext) {
    let _dir = setup(cx);
    let (finish, mut wait_for) = futures::channel::mpsc::unbounded::<()>();
    let hook = Rc::new(RefCell::new(Some(async move {
        futures::StreamExt::next(&mut wait_for).await;
    })));
    let resumed = Rc::new(Cell::new(0));
    let resume = resumed.clone();
    cx.update(|cx| {
        dr_shell::Settings::update(cx, |f| {
            f.set(
                dr_shell::settings::registry::UI_LOCALE,
                "zh-CN".into(),
                None,
            )
            .ok()
        });
        release::before_release(cx, move |_| {
            let first = hook.borrow_mut().take();
            async move {
                if let Some(first) = first {
                    first.await;
                }
                Err("sqlite: database or disk is full".into())
            }
            .boxed_local()
        });
        release::after_release(cx, move |_| resume.set(resume.get() + 1));
    });
    let opening = cx.update(|cx| dr_shell::open_workspace(cx, |_, _| {}));
    cx.run_until_parked();
    let window = futures::executor::block_on(opening).unwrap();
    let said = |window: gpui::WindowHandle<dr_shell::Workspace>, cx: &mut TestAppContext| {
        window
            .read_with(cx, |ws, _| ws.toast.as_ref().map(|t| t.text.to_string()))
            .unwrap()
    };
    cx.update(quit::request);
    cx.run_until_parked();
    assert_eq!(said(window, cx), None);
    cx.executor().advance_clock(Duration::from_secs(8));
    cx.run_until_parked();
    assert_eq!(said(window, cx).as_deref(), Some("正在退出…"));

    finish.unbounded_send(()).unwrap();
    wait(cx, || resumed.get() == 1);
    cx.run_until_parked();
    let full = "没有退出：磁盘满了，还有字没存上。腾出空间后再退出。";
    assert_eq!(said(window, cx).as_deref(), Some(full));

    cx.update_window(*window, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    cx.update(quit::request);
    wait(cx, || resumed.get() == 2);
    cx.run_until_parked();
    let window = cx.windows()[0]
        .downcast::<dr_shell::Workspace>()
        .expect("the window it is said in");
    assert_eq!(said(window, cx).as_deref(), Some(full));
    close(cx);
}

#[gpui::test]
fn replacement_resumes_after_the_failed_or_new_library_is_installed(cx: &mut TestAppContext) {
    let original = setup(cx);
    let new = tempfile::tempdir().unwrap();
    let new_store =
        dr_store::Library::open(new.path(), dr_workspace::library_options(VERSION)).unwrap();
    seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED)
        .unwrap()
        .write_to(&new_store)
        .unwrap();
    new_store.close().unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let resumed = seen.clone();
    let first = Rc::new(RefCell::new(None));
    let done = first.clone();
    let called = seen.clone();
    cx.update(|cx| {
        release::before_release(cx, |_| async { Ok(()) }.boxed_local());
        release::after_release(cx, move |cx| {
            assert!(!release::is_releasing(cx));
            usable(cx);
            resumed.borrow_mut().push(root(cx));
        });
        library::replace(
            cx,
            |_, _| Err("swap failed".into()),
            move |outcome, cx| {
                assert_eq!(
                    called.borrow().last(),
                    Some(&root(cx)),
                    "resume precedes done"
                );
                *done.borrow_mut() = Some(outcome);
            },
        );
    });
    wait(cx, || first.borrow().is_some());
    assert_eq!(first.borrow().as_ref().unwrap(), &Err("swap failed".into()));
    assert_eq!(seen.borrow().as_slice(), [original.path()]);

    let second = Rc::new(RefCell::new(None));
    let done = second.clone();
    let called = seen.clone();
    let new_root = new.path().to_owned();
    cx.update(|cx| {
        library::replace(
            cx,
            move |_, options| {
                dr_store::Library::open(&new_root, options).map_err(|error| error.to_string())
            },
            move |outcome, cx| {
                assert_eq!(
                    called.borrow().last(),
                    Some(&root(cx)),
                    "new services precede done"
                );
                *done.borrow_mut() = Some(outcome);
            },
        );
    });
    wait(cx, || second.borrow().is_some());
    assert_eq!(second.borrow().as_ref().unwrap(), &Ok(()));
    assert_eq!(seen.borrow().as_slice(), [original.path(), new.path()]);
    cx.update(|cx| assert!(!release::is_releasing(cx)));
    close(cx);
}

#[gpui::test]
fn refused_shutdown_restores_the_gate_and_service_without_running_the_job(cx: &mut TestAppContext) {
    let original = setup(cx);
    let held = cx.update(|cx| cx.global::<Services>().library.clone().unwrap());
    let resumed = Rc::new(Cell::new(false));
    let resume = resumed.clone();
    let completed = Rc::new(RefCell::new(None));
    let done = completed.clone();
    cx.update(|cx| {
        release::after_release(cx, move |cx| {
            assert!(!release::is_releasing(cx));
            usable(cx);
            resume.set(true);
        });
        library::replace(
            cx,
            |_, _| unreachable!("held workspace prevents shutdown"),
            move |outcome, _| {
                *done.borrow_mut() = Some(outcome);
            },
        );
    });
    wait(cx, || completed.borrow().is_some());
    assert!(
        completed
            .borrow()
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap_err()
            .contains("could not be closed")
    );
    assert!(resumed.get());
    cx.update(|cx| {
        assert_eq!(root(cx), original.path());
        usable(cx);
    });
    drop(held);
    close(cx);
}

struct InputProbe {
    input: gpui::Entity<dr_ui::input::TextField>,
    clicks: Rc<Cell<usize>>,
    _blur: gpui::Subscription,
}

impl gpui::Render for InputProbe {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{
            InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
            Styled as _,
        };
        let clicks = self.clicks.clone();
        gpui::div()
            .p(gpui::px(40.0))
            .flex()
            .flex_col()
            .child(self.input.clone())
            .child(
                gpui::div()
                    .id("release-test-write")
                    .debug_selector(|| "release-test-write".into())
                    .w(gpui::px(100.0))
                    .h(gpui::px(30.0))
                    .child("+")
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
            )
    }
}

fn pending_release_blocks_author_input(cx: &mut TestAppContext, quitting: bool) {
    use gpui::{AppContext as _, Focusable as _};
    let _dir = setup(cx);
    let form = Rc::new(RefCell::new(None));
    let made = form.clone();
    let clicks = Rc::new(Cell::new(0));
    let clicked = clicks.clone();
    let blurs = Rc::new(Cell::new(0));
    let blurred = blurs.clone();
    let name = cx.update(|cx| {
        let ws = cx.global::<Services>().library.as_ref().unwrap();
        ws.call(&Actor::User, "book.list", json!({})).unwrap()["output"][0]["name"]
            .as_str()
            .unwrap()
            .to_owned()
    });
    cx.update(|cx| {
        dr_shell::pages::set_v3_home(cx, move |_, window, cx| {
            let view = cx.new(|cx| {
                let input =
                    cx.new(|cx| dr_ui::input::TextField::new("release-test-input", window, cx));
                let blurred = blurred.clone();
                let sub = cx.subscribe(&input, move |_, _, event, _| {
                    if matches!(event, dr_ui::input::FieldEvent::Blurred) {
                        blurred.set(blurred.get() + 1);
                    }
                });
                InputProbe {
                    input,
                    clicks: clicked.clone(),
                    _blur: sub,
                }
            });
            *made.borrow_mut() = Some(view.clone());
            view.into()
        });
    });
    let (workspace, cx) = cx.add_window_view(dr_shell::Workspace::new);
    let deadline = Instant::now() + Duration::from_secs(20);
    while form.borrow().is_none()
        || workspace.read_with(cx, |ws, _| ws.book.is_empty())
        || cx.debug_bounds("release-test-write").is_none()
    {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "the workspace did not open Home");
        std::thread::sleep(Duration::from_millis(2));
    }
    let first_form = form.borrow().clone().unwrap();
    let input = first_form.read_with(cx, |f, _| f.input.clone());
    let other_window = cx.cx.add_window(dr_shell::Workspace::new);
    let mut other = gpui::VisualTestContext::from_window(other_window.into(), &cx.cx);
    let deadline = Instant::now() + Duration::from_secs(20);
    while form.borrow().as_ref() == Some(&first_form)
        || other.debug_bounds("release-test-write").is_none()
    {
        other.update(|window, cx| window.draw(cx).clear(cx));
        other.run_until_parked();
        assert!(
            Instant::now() < deadline,
            "the second workspace did not open Home"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let other_input = form
        .borrow()
        .as_ref()
        .unwrap()
        .read_with(&other, |f, _| f.input.clone());
    other.update(|window, cx| {
        window.activate_window();
        other_input.focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    other.simulate_input(&name);
    other.update(|window, cx| window.draw(cx).clear(cx));
    let other_button = other.debug_bounds("release-test-write").unwrap();
    cx.update(|window, cx| {
        window.activate_window();
        input.focus_handle(cx).focus(window, cx);
        window.draw(cx).clear(cx);
    });
    cx.simulate_input(&name);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let button = cx.debug_bounds("release-test-write").unwrap();
    assert!(
        cx.update(|window, cx| input.focus_handle(cx).is_focused(window)),
        "first window focused before release"
    );
    assert!(
        other.update(|window, cx| other_input.focus_handle(cx).is_focused(window)),
        "second window focused before release"
    );
    assert_eq!(other_input.read_with(&other, |input, _| input.text()), name);
    let prior_blurs = blurs.get();
    // An inactive window has already emitted blur on deactivation. GPUI
    // suppresses duplicate blur events for its remembered focus handle.
    let active_windows = usize::from(cx.update(|w, _| w.is_window_active()))
        + usize::from(other.update(|w, _| w.is_window_active()));
    let (finish, waiting) = oneshot::channel();
    let mut waiting = Some(waiting);
    let quick = Rc::new(Cell::new(false));
    let ack = quick.clone();
    let observed_blurs = Rc::new(Cell::new(0));
    let seen = observed_blurs.clone();
    let resumed = Rc::new(Cell::new(false));
    let did_resume = resumed.clone();
    // This starts inside a checked-out window, as a menu or keyboard action
    // does. The release's synchronous prefix must not check it out again.
    cx.update(|_, cx| {
        release::before_release(cx, move |_| {
            let (ack, blurs, seen) = (ack.clone(), blurs.clone(), seen.clone());
            async move {
                seen.set(blurs.get());
                ack.set(true);
                Ok(())
            }
            .boxed_local()
        });
        release::before_release(cx, move |_| {
            let waiting = waiting.take().unwrap();
            async move { waiting.await.unwrap() }.boxed_local()
        });
        release::after_release(cx, move |_| did_resume.set(true));
        if quitting {
            quit::request(cx);
        } else {
            library::replace(cx, |_, _| unreachable!("preparation will fail"), |_, _| {});
        }
    });
    cx.run_until_parked();
    assert!(
        quick.get(),
        "the fast service acknowledged while the other waits"
    );
    assert_eq!(
        observed_blurs.get() - prior_blurs,
        active_windows,
        "active inputs blur before every service's flush"
    );
    assert!(cx.debug_bounds("release-input-barrier").is_some());
    cx.simulate_input(&name);
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.simulate_keystrokes("tab");
    cx.simulate_input(&name);
    assert_eq!(input.read_with(cx, |input, _| input.text()), name);
    assert!(other.debug_bounds("release-input-barrier").is_some());
    other.simulate_input(&name);
    other.simulate_click(other_button.center(), gpui::Modifiers::none());
    other.simulate_keystrokes("tab");
    other.simulate_input(&name);
    assert_eq!(other_input.read_with(&other, |input, _| input.text()), name);
    assert_eq!(
        clicks.get(),
        0,
        "a drained service cannot receive another click"
    );
    finish.send(Err("keep the library open".into())).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !resumed.get() {
        cx.run_until_parked();
        assert!(Instant::now() < deadline, "release did not resume");
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("release-input-barrier").is_none());
    assert!(cx.update(|window, cx| input.focus_handle(cx).is_focused(window)));
    cx.simulate_input(&name);
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    assert_eq!(input.read_with(cx, |input, _| input.text()), name.repeat(2));
    assert_eq!(clicks.get(), 1);
    other.update(|window, cx| window.draw(cx).clear(cx));
    assert!(other.debug_bounds("release-input-barrier").is_none());
    assert!(other.update(|window, cx| other_input.focus_handle(cx).is_focused(window)));
    other.simulate_input(&name);
    other.simulate_click(other_button.center(), gpui::Modifiers::none());
    assert_eq!(
        other_input.read_with(&other, |input, _| input.text()),
        name.repeat(2)
    );
    assert_eq!(clicks.get(), 2);
}

#[gpui::test]
fn ordinary_quit_freezes_input_until_every_service_finishes(cx: &mut TestAppContext) {
    pending_release_blocks_author_input(cx, true);
}

#[gpui::test]
fn replacement_freezes_input_until_every_service_finishes(cx: &mut TestAppContext) {
    pending_release_blocks_author_input(cx, false);
}
