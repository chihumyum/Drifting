//! Hosted's quota turning away an asset the author adds (2026-12-17 作者定,
//! 0.1's `hostedQuota.exceeded`): the window in front says so with what is
//! used and the quota, sized the way 0.1's `formatStorageBytes` sizes them.

use dr_shell::sync::{format_storage_bytes, quota_refusal_text, show_quota_refusal};
use dr_shell::{Services, SettingsFile, ShellInfo, Workspace};
use dr_testkit::seed::{self, Preset};
use dr_workspace::Workspace as Library;
use gpui::TestAppContext;

const VERSION: &str = "sync-quota-test";
const MIB: u64 = 1024 * 1024;

#[test]
fn sizes_read_the_way_01_wrote_them() {
    assert_eq!(format_storage_bytes(0), "0 KB");
    assert_eq!(format_storage_bytes(512 * 1024), "512 KB");
    assert_eq!(format_storage_bytes(MIB + MIB / 2), "1.5 MB");
    assert_eq!(format_storage_bytes(12 * MIB), "12 MB");
    assert_eq!(format_storage_bytes(500 * MIB), "500 MB");
}

#[gpui::test]
fn a_refused_asset_is_told_in_the_window_in_front(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let made = seed::generate_v3(Preset::Tiny, seed::DEFAULT_SEED).unwrap();
    let lib = Library::open_dir(dir.path(), VERSION).unwrap();
    made.write_to(lib.library()).unwrap();
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services {
                library: Some(lib),
                ..Services::default()
            },
            SettingsFile::in_memory(),
            cx,
        );
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    cx.run_until_parked();
    let (used, quota) = (498 * MIB, 500 * MIB);
    cx.update(|_, cx| show_quota_refusal(used, quota, cx));
    cx.run_until_parked();
    let shown = view.read_with(cx, |ws, _| ws.toast.as_ref().map(|t| t.text.clone()));
    let expected = cx.update(|_, cx| quota_refusal_text(used, quota, cx));
    assert_eq!(shown, Some(expected.clone()));
    let expected_words = cx.update(|_, cx| {
        dr_shell::strings::tf(
            cx,
            dr_i18n::keys::hosted_quota::EXCEEDED,
            &[("used", &"498 MB"), ("quota", &"500 MB")],
        )
    });
    assert_eq!(expected, expected_words);
}

/// X-saf-3: with the disk full every key said so again, and the notice faded
/// in from nothing each time. The same one stays up, and longer.
#[gpui::test]
fn the_same_notice_again_only_stays_longer(cx: &mut TestAppContext) {
    use std::time::Duration;
    cx.update(|cx| {
        let _ = dr_ui::init(cx);
        dr_shell::init(
            ShellInfo {
                app_name: "Drifting Next",
                bundle_id: "cc.drifting.next.dev",
                version: VERSION,
                url_scheme: "drifting-next-dev",
                forced_appearance: None,
            },
            Services::default(),
            SettingsFile::in_memory(),
            cx,
        );
    });
    let (view, cx) = cx.add_window_view(Workspace::new);
    let say = |cx: &mut gpui::VisualTestContext, text: &'static str| {
        view.update(cx, |ws, cx| {
            ws.toast_error(text, cx);
            ws.toast.clone().unwrap()
        })
    };
    let first = say(cx, "没有存下来");
    cx.executor().advance_clock(Duration::from_secs(4));
    assert_eq!(say(cx, "没有存下来"), first, "the same notice");
    cx.executor().advance_clock(Duration::from_secs(4));
    assert_eq!(
        view.read_with(cx, |ws, _| ws.toast.clone()),
        Some(first.clone()),
        "for six seconds from the last time"
    );
    let other = say(cx, "另一句");
    assert_ne!(other, first);
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |ws, _| ws.toast.clone()), None);
}
