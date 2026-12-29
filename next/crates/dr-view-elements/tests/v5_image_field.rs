//! V5 `image` field placeholder, folder-trash restore, and purged-placeholder clear
//! (`v5-tracks.md` line 417).

use std::rc::Rc;
use std::time::{Duration, Instant};

use dr_shell::{
    Services, SettingsFile, ShellInfo, book::Book, pages::PageViewHost, v3::ModuleHost,
};
use dr_view_elements::fields::v3::TypedFields;
use dr_workspace::{Actor, Workspace, commands::v3::types::FieldDef};
use gpui::{TestAppContext, VisualTestContext, WeakEntity, px, size};
use serde_json::{Value, json};

fn call(ws: &Workspace, name: &str, input: Value) -> Value {
    ws.call(&Actor::User, name, input)
        .unwrap_or_else(|e| panic!("{name}: {e}"))["output"]
        .clone()
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, cx| {
        w.simulate_next_frame(cx);
        w.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn image_field_shows_gone_placeholder_restores_trashed_folder_and_clears_purged_id(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(
        dr_store::Library::open(
            dir.path().join("lib"),
            dr_workspace::library_options("test"),
        )
        .unwrap(),
        Default::default(),
    )
    .unwrap();
    let book = call(&ws, "project.create", json!({"name": "图片字段占位"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let entry =
        dr_testkit::seed::acceptance::novel_entry(&ws, &book, "tpl-idea", "守塔人", None)["id"]
            .as_str()
            .unwrap()
            .to_owned();

    let def: FieldDef =
        serde_json::from_value(json!({"id": "avatar", "name": "肖像", "field_type": "image"}))
            .unwrap();
    let module = json!({
        "id": "mod-profile",
        "name": "档案",
        "kind": "fields",
        "config": { "defs": [def] }
    });
    call(
        &ws,
        "entry_template.put_module",
        json!({"book": book, "template": "tpl-idea", "module": module}),
    );

    let folder = call(
        &ws,
        "asset_folder.create",
        json!({"book": book, "name": "立绘"}),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let png_path = dir.path().join("守塔人肖像.png");
    std::fs::write(&png_path, dr_testkit::media::png(320, 320)).unwrap();
    let asset_id = dr_model::id::new_uuid_v7();
    let stored = ws
        .library()
        .import_asset(&dr_store::asset::SourceImport {
            book_id: &book,
            asset_id: &asset_id,
            source: &png_path,
            mime: "image/png",
            ext: "png",
            dimensions: Some((320, 320)),
            limit: dr_store::asset::MAX_COPY_BYTES,
        })
        .unwrap();
    let asset = call(
        &ws,
        "asset.put",
        json!({
            "book": book,
            "id": asset_id,
            "name": "守塔人肖像",
            "kind": "image",
            "mime": "image/png",
            "size": stored.size,
            "sha256": stored.sha256,
            "width": 320,
            "height": 320,
            "folder": folder,
        }),
    )["id"]
        .as_str()
        .unwrap()
        .to_owned();

    call(
        &ws,
        "module.set_field",
        json!({
            "book": book,
            "entry": entry,
            "module": "mod-profile",
            "field": "avatar",
            "value": asset,
        }),
    );

    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(dr_ui::Appearance::Light),
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        }
    });

    let loaded = Rc::new(Book::load(&ws, &book).unwrap());
    let host = ModuleHost {
        page: PageViewHost {
            workspace: WeakEntity::new_invalid(),
            library: ws.clone(),
            book_id: book.clone(),
            book: loaded,
        },
        entry: entry.clone(),
        module: serde_json::from_value(module).unwrap(),
    };
    let window = cx.add_window(|w, cx| TypedFields::new(host, w, cx));
    let view = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|w, _| w.activate_window());
    vcx.simulate_resize(size(px(1000.0), px(700.0)));

    let wait_ready = |vcx: &mut VisualTestContext, cond: &dyn Fn(&TypedFields) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            draw(vcx);
            if view.read_with(vcx, |v, _| v.is_settled() && cond(v)) {
                return;
            }
            assert!(Instant::now() < deadline, "TypedFields timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    wait_ready(&mut vcx, &|v| !v.image_is_gone("avatar"));

    // Trashing the parent folder turns the image field into a restorable `.gone` placeholder.
    call(
        &ws,
        "asset_folder.trash",
        json!({"book": book, "id": folder}),
    );
    wait_ready(&mut vcx, &|v| {
        v.image_is_gone("avatar") && v.image_can_restore("avatar")
    });

    // Restoring from the field placeholder restores the folder and returns to live state.
    view.update(&mut vcx, |v, cx| v.restore_image_field("avatar", cx));
    wait_ready(&mut vcx, &|v| !v.image_is_gone("avatar"));

    // Purging a file empties the fields that hold it, in a trashed entry
    // too, and taking the entry's deletion back leaves them empty.
    call(&ws, "entry.trash", json!({"book": book, "id": entry}));
    call(&ws, "asset.trash", json!({"book": book, "id": asset}));
    call(&ws, "asset.purge", json!({"book": book, "id": asset}));
    ws.undo_in(&Actor::User, &book, None).unwrap();
    let at = json!({"book": book, "entry": entry, "module": "mod-profile"});
    assert!(call(&ws, "module.read", at)["fields"]["avatar"].is_null());

    // Another device that had not heard of it put the file there meanwhile:
    // the purged id reads as a missing placeholder, not restorable in book.
    let doc = format!("book:{book}");
    let stored = ws.library().updates_since(&doc, 0).unwrap();
    let stored: Vec<_> = stored.into_iter().map(|update| update.bytes).collect();
    let mut other = dr_doc::v3::BookDocV3::load(book.parse().unwrap(), 4242, &stored).unwrap();
    let before = other.version();
    let avatar = dr_model::v3::FieldValue::Text(asset.clone());
    other
        .edit(dr_model::origin::Origin::User, |txn| {
            txn.entries().entry(&entry.parse().unwrap())?.set_field(
                &"mod-profile".parse().unwrap(),
                "avatar",
                Some(&avatar),
            )?;
            Ok(())
        })
        .0
        .unwrap();
    let bytes = other.export_updates_since(&before).unwrap();
    ws.import_remote(&doc, None, bytes, &Actor::Sync).unwrap();
    let reloaded = Rc::new(Book::load(&ws, &book).unwrap());
    view.update(&mut vcx, |v, cx| v.refresh(reloaded, cx));
    wait_ready(&mut vcx, &|v| {
        v.image_is_gone("avatar") && !v.image_can_restore("avatar")
    });

    // Clearing removes the dangling placeholder value cleanly.
    view.update(&mut vcx, |v, cx| v.clear_image_field("avatar", cx));
    wait_ready(&mut vcx, &|v| !v.image_is_gone("avatar"));
    let stored = call(
        &ws,
        "module.read",
        json!({"book": book, "entry": entry, "module": "mod-profile"}),
    )["fields"]["avatar"]
        .clone();
    assert!(
        stored.is_null(),
        "expected cleared image field to be null, got {stored}"
    );
}

#[gpui::test]
fn image_field_picker_shows_thumbnail_grid_and_selects_or_clears_image(cx: &mut TestAppContext) {
    use gpui::Modifiers;

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(
        dr_store::Library::open(
            dir.path().join("lib"),
            dr_workspace::library_options("test"),
        )
        .unwrap(),
        Default::default(),
    )
    .unwrap();
    let book = call(&ws, "project.create", json!({"name": "肖像选择"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let entry =
        dr_testkit::seed::acceptance::novel_entry(&ws, &book, "tpl-idea", "守塔人", None)["id"]
            .as_str()
            .unwrap()
            .to_owned();

    let def: FieldDef =
        serde_json::from_value(json!({"id": "avatar", "name": "肖像", "field_type": "image"}))
            .unwrap();
    let module = json!({
        "id": "mod-profile",
        "name": "档案",
        "kind": "fields",
        "config": { "defs": [def] }
    });
    call(
        &ws,
        "entry_template.put_module",
        json!({"book": book, "template": "tpl-idea", "module": module}),
    );

    let import_image = |name: &str, file: &str, width: u32, height: u32| -> String {
        let path = dir.path().join(file);
        std::fs::write(&path, dr_testkit::media::png(width, height)).unwrap();
        let asset_id = dr_model::id::new_uuid_v7();
        let stored = ws
            .library()
            .import_asset(&dr_store::asset::SourceImport {
                book_id: &book,
                asset_id: &asset_id,
                source: &path,
                mime: "image/png",
                ext: "png",
                dimensions: Some((width, height)),
                limit: dr_store::asset::MAX_COPY_BYTES,
            })
            .unwrap();
        call(
            &ws,
            "asset.put",
            json!({
                "book": book,
                "id": asset_id,
                "name": name,
                "kind": "image",
                "mime": "image/png",
                "size": stored.size,
                "sha256": stored.sha256,
                "width": width,
                "height": height,
            }),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    let first = import_image("海边肖像", "portrait-a.png", 240, 240);
    let second = import_image("雨夜侧影", "portrait-b.png", 320, 240);
    assert_ne!(first, second);

    cx.update(|cx| {
        if cx.try_global::<dr_shell::strings::Strings>().is_none() {
            dr_shell::init(
                ShellInfo {
                    app_name: "Drifting Next",
                    bundle_id: "cc.drifting.next.dev",
                    version: "test",
                    url_scheme: "drifting-next-dev",
                    forced_appearance: Some(dr_ui::Appearance::Light),
                },
                Services::default(),
                SettingsFile::in_memory(),
                cx,
            );
        }
    });

    let loaded = Rc::new(Book::load(&ws, &book).unwrap());
    let host = ModuleHost {
        page: PageViewHost {
            workspace: WeakEntity::new_invalid(),
            library: ws.clone(),
            book_id: book.clone(),
            book: loaded,
        },
        entry: entry.clone(),
        module: serde_json::from_value(module).unwrap(),
    };
    let window = cx.add_window(|w, cx| TypedFields::new(host, w, cx));
    let view = window.root(cx).unwrap();
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|w, _| w.activate_window());
    vcx.simulate_resize(size(px(1000.0), px(700.0)));

    let wait_until =
        |vcx: &mut VisualTestContext, what: &str, cond: &dyn Fn(&mut VisualTestContext) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                draw(vcx);
                if cond(vcx) {
                    return;
                }
                assert!(Instant::now() < deadline, "timed out: {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };

    let click_selector = |vcx: &mut VisualTestContext, sel: &'static str| {
        draw(vcx);
        let pos = vcx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("missing selector {sel}"))
            .center();
        vcx.simulate_mouse_move(pos, None, Modifiers::none());
        draw(vcx);
        vcx.simulate_click(pos, Modifiers::none());
        draw(vcx);
    };

    wait_until(&mut vcx, "mount rendered and images loaded", &|vcx| {
        vcx.debug_bounds("v3-mount-mod-profile-avatar-empty")
            .is_some()
            && view.read_with(vcx, |v, _| v.is_settled())
    });

    // Click the image field mount to open the visual thumbnail grid picker.
    click_selector(&mut vcx, "v3-mount-mod-profile-avatar-empty");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        draw(&mut vcx);
        if vcx
            .debug_bounds("v3-field-menu-mod-profile-avatar")
            .is_some()
            && vcx.debug_bounds("v3-field-image-menu-row-0").is_some()
            && vcx.debug_bounds("v3-field-image-menu-row-1").is_some()
            && vcx.debug_bounds("v3-field-image-menu-row-2").is_some()
        {
            break;
        }
        if Instant::now() >= deadline {
            panic!(
                "timed out: visual image picker tiles rendered: menu={:?}, row0={:?}, row1={:?}, row2={:?}, mount_empty={:?}",
                vcx.debug_bounds("v3-field-menu-mod-profile-avatar"),
                vcx.debug_bounds("v3-field-image-menu-row-0"),
                vcx.debug_bounds("v3-field-image-menu-row-1"),
                vcx.debug_bounds("v3-field-image-menu-row-2"),
                vcx.debug_bounds("v3-mount-mod-profile-avatar-empty"),
            );
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    let tile1 = vcx.debug_bounds("v3-field-image-menu-row-1").unwrap();
    let tile2 = vcx.debug_bounds("v3-field-image-menu-row-2").unwrap();
    assert!(
        tile1.size.height >= px(80.0) && tile2.size.height >= px(80.0),
        "image tiles render thumbnail previews (76px preview + label): tile1={tile1:?}, tile2={tile2:?}"
    );
    assert!(
        (tile1.origin.y - tile2.origin.y).abs() <= px(2.0) && tile2.left() > tile1.right(),
        "image tiles sit side-by-side in the visual grid: tile1={tile1:?}, tile2={tile2:?}"
    );

    // Selecting the second tile writes that asset id, closes the picker, and shows the picture in the mount.
    click_selector(&mut vcx, "v3-field-image-menu-row-2");
    wait_until(&mut vcx, "second image persisted and rendered", &|vcx| {
        vcx.debug_bounds("v3-field-menu-mod-profile-avatar")
            .is_none()
            && vcx
                .debug_bounds("v3-mount-mod-profile-avatar-picture")
                .is_some()
            && view.read_with(vcx, |v, _| v.is_settled())
            && call(
                &ws,
                "module.read",
                json!({"book": book, "entry": entry, "module": "mod-profile"}),
            )["fields"]["avatar"]
                == second
    });
    assert_ne!(first, second);

    // Re-opening the picker and selecting the Unset row clears the field cleanly.
    click_selector(&mut vcx, "v3-mount-mod-profile-avatar-picture");
    wait_until(&mut vcx, "picker re-opened", &|vcx| {
        vcx.debug_bounds("v3-field-image-menu-row-0").is_some()
    });
    click_selector(&mut vcx, "v3-field-image-menu-row-0");
    wait_until(&mut vcx, "image field cleared", &|vcx| {
        vcx.debug_bounds("v3-field-menu-mod-profile-avatar")
            .is_none()
            && vcx
                .debug_bounds("v3-mount-mod-profile-avatar-empty")
                .is_some()
            && view.read_with(vcx, |v, _| v.is_settled())
            && call(
                &ws,
                "module.read",
                json!({"book": book, "entry": entry, "module": "mod-profile"}),
            )["fields"]["avatar"]
                .is_null()
    });

    // ENT-031: only the pointer could pick, and Escape did nothing.
    click_selector(&mut vcx, "v3-mount-mod-profile-avatar-empty");
    wait_until(&mut vcx, "picker opened for the keys", &|vcx| {
        vcx.debug_bounds("v3-field-image-menu-row-1").is_some()
    });
    vcx.simulate_keystrokes("down down enter");
    wait_until(&mut vcx, "first image picked with the keys", &|vcx| {
        vcx.debug_bounds("v3-field-menu-mod-profile-avatar")
            .is_none()
            && view.read_with(vcx, |v, _| v.is_settled())
            && call(
                &ws,
                "module.read",
                json!({"book": book, "entry": entry, "module": "mod-profile"}),
            )["fields"]["avatar"]
                == first
    });
    click_selector(&mut vcx, "v3-mount-mod-profile-avatar-picture");
    wait_until(&mut vcx, "picker opened again", &|vcx| {
        vcx.debug_bounds("v3-field-image-menu-row-1").is_some()
    });
    vcx.simulate_keystrokes("down escape");
    draw(&mut vcx);
    assert!(
        vcx.debug_bounds("v3-field-menu-mod-profile-avatar")
            .is_none()
    );
    let kept = call(
        &ws,
        "module.read",
        json!({"book": book, "entry": entry, "module": "mod-profile"}),
    );
    assert_eq!(kept["fields"]["avatar"], first);
}
