//! G1's mounted editor navigation. Async block lookup retains the originating
//! library/book and checks them again before opening a versioned shell URL.
use gpui::App;

pub fn init(cx: &mut App) {
    dr_editor::file_host::set_host(
        cx,
        dr_editor::file_host::EditorFileCallbacks {
            strings: std::rc::Rc::new(|cx| {
                use dr_i18n::keys::v5_files as k;
                dr_editor::file_host::EditorFileStrings {
                    slash_image_or_pdf: dr_shell::t(cx, k::SLASH_IMAGE_OR_PDF),
                    find_file: dr_shell::t(cx, k::FIND_FILE),
                    all_folders: dr_shell::t(cx, k::ALL_FOLDERS),
                    pick_from_computer: crate::media::from_outside(cx),
                    empty: dr_shell::t(cx, k::EMPTY),
                    prose_caption_placeholder: dr_shell::t(cx, k::PROSE_CAPTION_PLACEHOLDER),
                    size_heading: dr_shell::t(cx, k::SIZE_HEADING),
                    size_small: dr_shell::t(cx, k::SIZE_SMALL),
                    size_medium: dr_shell::t(cx, k::SIZE_MEDIUM),
                    size_full: dr_shell::t(cx, k::SIZE_FULL),
                    align_heading: dr_shell::t(cx, k::ALIGN_HEADING),
                    align_left: dr_shell::t(cx, k::ALIGN_LEFT),
                    align_center: dr_shell::t(cx, k::ALIGN_CENTER),
                    align_right: dr_shell::t(cx, k::ALIGN_RIGHT),
                    open: dr_shell::t(cx, k::OPEN),
                    locate_in_library: dr_shell::t(cx, k::LOCATE_IN_LIBRARY),
                    remove_from_prose: dr_shell::t(cx, k::REMOVE_FROM_PROSE),
                    restore: dr_shell::t(cx, k::RESTORE),
                    gone: dr_shell::t(cx, k::GONE),
                    kind_image: dr_shell::t(cx, k::KIND_IMAGE),
                    kind_pdf: dr_shell::t(cx, k::KIND_PDF),
                    write_comment: dr_shell::t(cx, dr_i18n::keys::v3_review::WRITE_COMMENT),
                    draw_region_comment: dr_shell::t(
                        cx,
                        dr_i18n::keys::v3_review::DRAW_REGION_COMMENT,
                    ),
                    hand_to_agent: dr_shell::t(cx, dr_i18n::keys::v3_review::HAND_TO_AGENT),
                    fmt_body: dr_shell::t(cx, dr_i18n::keys::k4_pages::BODY),
                    fmt_h1: dr_shell::t(cx, dr_i18n::keys::k4_pages::H1),
                    fmt_h2: dr_shell::t(cx, dr_i18n::keys::k4_pages::H2),
                    fmt_h3: dr_shell::t(cx, dr_i18n::keys::k4_pages::H3),
                    fmt_quote: dr_shell::t(cx, dr_i18n::keys::k4_pages::QUOTE),
                    fmt_bold: dr_shell::t(cx, dr_i18n::keys::editor_ui::FMT_BOLD),
                    fmt_italic: dr_shell::t(cx, dr_i18n::keys::editor_ui::FMT_ITALIC),
                    fmt_underline: dr_shell::t(cx, dr_i18n::keys::editor_ui::FMT_UNDERLINE),
                    fmt_strike: dr_shell::t(cx, dr_i18n::keys::editor_ui::FMT_STRIKE),
                    fmt_inline_code: dr_shell::t(cx, dr_i18n::keys::editor_ui::FMT_INLINE_CODE),
                    fmt_highlight: dr_shell::t(cx, dr_i18n::keys::editor_ui::FMT_HIGHLIGHT),
                    bar_add_comment: dr_shell::t(cx, dr_i18n::keys::editor_ui::BAR_ADD_COMMENT),
                    slash_entry_link: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_ENTRY_LINK),
                    slash_todo: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_TODO),
                    slash_comment: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_COMMENT),
                    slash_position_link: dr_shell::t(
                        cx,
                        dr_i18n::keys::editor_ui::SLASH_POSITION_LINK,
                    ),
                    slash_bullet_list: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_BULLET_LIST),
                    slash_ordered_list: dr_shell::t(
                        cx,
                        dr_i18n::keys::editor_ui::SLASH_ORDERED_LIST,
                    ),
                    slash_task_list: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_TASK_LIST),
                    slash_rule: dr_shell::t(cx, dr_i18n::keys::k4_pages::RULE),
                    slash_table: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_TABLE),
                    slash_code_block: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_CODE_BLOCK),
                    slash_callout: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_CALLOUT),
                    slash_align_center: dr_shell::t(
                        cx,
                        dr_i18n::keys::editor_ui::SLASH_ALIGN_CENTER,
                    ),
                    slash_align_right: dr_shell::t(cx, dr_i18n::keys::editor_ui::SLASH_ALIGN_RIGHT),
                    mention_create_entry_prefix: dr_shell::t(
                        cx,
                        dr_i18n::keys::editor_ui::MENTION_CREATE_ENTRY_PREFIX,
                    ),
                    mention_create_entry_suffix: dr_shell::t(
                        cx,
                        dr_i18n::keys::editor_ui::MENTION_CREATE_ENTRY_SUFFIX,
                    ),
                    table_add_row: dr_shell::t(cx, dr_i18n::keys::editor_ui::TABLE_ADD_ROW),
                    table_add_col: dr_shell::t(cx, dr_i18n::keys::editor_ui::TABLE_ADD_COL),
                    table_delete_row: dr_shell::t(cx, dr_i18n::keys::editor_ui::TABLE_DELETE_ROW),
                    table_delete_col: dr_shell::t(cx, dr_i18n::keys::editor_ui::TABLE_DELETE_COL),
                    table_delete: dr_shell::t(cx, dr_i18n::keys::editor_ui::TABLE_DELETE),
                    table_header_row: dr_shell::t(
                        cx,
                        dr_i18n::keys::material_editor::table::HEADER_ROW,
                    ),
                }
            }),
            format_page_count: std::rc::Rc::new(|pages, cx| {
                dr_shell::strings::tp(cx, dr_i18n::keys::v5_files::PAGE_COUNT, pages as u64, &[])
                    .to_string()
            }),
            pasted_image_title: std::rc::Rc::new(|cx| {
                let prefix = dr_shell::t(cx, dr_i18n::keys::v5_files::PASTED_IMAGE);
                dr_view_material::import::pasted_image_title(prefix.as_ref())
            }),
            import_paths: std::sync::Arc::new(Box::new(|ws, book, paths| {
                let report = dr_view_material::import::import_paths(ws, book, None, paths);
                dr_editor::file_host::Imported {
                    files: report.imported.into_iter().map(imported).collect(),
                    failed: report
                        .skipped
                        .into_iter()
                        .find(|(path, why)| {
                            why != dr_view_material::import::QUOTA_REFUSED && !path.is_dir()
                        })
                        .map(|(_, why)| why),
                }
            })),
            import_bytes: std::sync::Arc::new(Box::new(|ws, book, bytes, title| {
                dr_view_material::import::import_bytes(ws, book, None, bytes, title)
                    .map(imported)
                    .map_err(|why| match why.as_str() {
                        // The sync has told the author.
                        dr_view_material::import::QUOTA_REFUSED => {
                            dr_editor::file_host::NotTaken::Told
                        }
                        _ => why.into(),
                    })
            })),
            pdf_pages: std::sync::Arc::new(Box::new(|ws, asset_id| {
                let source = ws
                    .library()
                    .asset(asset_id, dr_store::asset::Variant::Source)
                    .ok()??;
                let bytes = std::fs::read(&source.path).ok()?;
                dr_view_material::media::PdfDoc::open(bytes)
                    .ok()
                    .map(|d| d.pages.len())
            })),
            locate_in_library: std::rc::Rc::new(|asset_id, _window, cx| {
                let id = asset_id.to_owned();
                dr_shell::workspace::with_workspace(cx, move |_, window, cx| {
                    let weak = cx.weak_entity();
                    dr_shell::pages::locate_asset(&weak, &id, window, cx);
                });
            }),
            trigger_flash: std::rc::Rc::new(|keys, cx| {
                dr_shell::pages::UsageFlash::trigger(keys, cx);
            }),
            flash_active: std::rc::Rc::new(|keys, window, cx| {
                dr_shell::pages::UsageFlash::strength_for(keys, window, cx) > 0.0
            }),
        },
    );
    dr_editor::links::set_clipboard_refusal(cx, |what, cx| {
        use dr_editor::links::Refused;
        let key = match what {
            Refused::Copy => dr_i18n::keys::v5_files::NOT_COPIED,
            Refused::Paste => dr_i18n::keys::v5_files::NOT_PASTED,
            Refused::File => dr_i18n::keys::v5_files::CANNOT_OPEN,
            Refused::Edit => dr_i18n::keys::k4_pages::SAVE_FAILED,
        };
        dr_shell::workspace::with_workspace(cx, move |ws, _, cx| {
            let text = dr_shell::t(cx, key);
            ws.toast_error(text, cx);
        });
    });
    dr_editor::links::set_v3_opener(cx, |library, book, link, cx| {
        if dr_shell::release::is_releasing(cx) {
            return;
        }
        let library = library.clone();
        let book = book.to_owned();
        let scope = std::ptr::from_ref(library.library()) as usize;
        let window = dr_shell::workspace::active_workspace(cx);
        if matches!(
            link.kind,
            dr_model::kind::EntityKind::Asset | dr_model::kind::EntityKind::Material
        ) {
            let asset_id = link.target.clone();
            let check_lib = library.clone();
            let check_book = book.clone();
            let check_id = asset_id.clone();
            let resolved = cx.background_executor().spawn(async move {
                dr_editor::v3::read(&check_lib, &check_book, move |v| {
                    v.assets().iter().any(|a| a.id.as_str() == check_id)
                })
                .ok()
                .filter(|alive| *alive)
                .and_then(|_| dr_model::id::MediaItemId::parse(&asset_id).ok())
            });
            cx.spawn(async move |cx| {
                let Some(id) = resolved.await else {
                    return;
                };
                let Some(window) = window else {
                    return;
                };
                cx.update(|cx| {
                    dr_shell::workspace::update_workspace(window, cx, move |ws, _, cx| {
                        if dr_shell::release::is_releasing(cx)
                            || ws.book_id != book
                            || ws.library.as_ref().is_none_or(|lib| {
                                std::ptr::from_ref(lib.library()) as usize != scope
                            })
                        {
                            return;
                        }
                        let target = dr_shell::nav::Target::Material(id);
                        ws.name_followed(&target, cx);
                        ws.open(target, dr_shell::nav::Open::PREVIEW, cx);
                    })
                });
            })
            .detach();
            return;
        }
        let resolved = cx.background_executor().spawn(async move {
            dr_editor::v3_link::resolve(&library, &book, &link).map(|address| (book, address))
        });
        cx.spawn(async move |cx| {
            let Ok((book, address)) = resolved.await else {
                return;
            };
            let Some(window) = window else {
                return;
            };
            cx.update(|cx| {
                dr_shell::workspace::update_workspace(window, cx, move |ws, window, cx| {
                    if dr_shell::release::is_releasing(cx)
                        || ws.book_id != book
                        || ws
                            .library
                            .as_ref()
                            .is_none_or(|lib| std::ptr::from_ref(lib.library()) as usize != scope)
                    {
                        return;
                    }
                    let href = address.format("drifting");
                    let dr_editor::v3_link::Endpoint::Entry { id, module } = address.endpoint;
                    ws.name_followed(&dr_shell::nav::Target::Entry { id, module }, cx);
                    ws.open_link(&href, window, cx);
                })
            });
        })
        .detach();
    });
}

fn imported(done: dr_view_material::import::Imported) -> dr_editor::file_host::ImportedFile {
    dr_editor::file_host::ImportedFile {
        id: done.material,
        reused: done.reused,
    }
}
