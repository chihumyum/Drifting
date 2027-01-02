//! Export every live project in the library as a relational Markdown ZIP
//! archive (Settings → 本地数据 「导出 Markdown ZIP」).

use std::time::SystemTime;

use dr_i18n::keys;
use gpui::App;

use crate::backup::{book_names, few, names_of};
use crate::book::start_dir;
use crate::dialog::{State, TransferDialog};

use keys::settings::account as k;

pub fn export_all(cx: &mut App) {
    let Some(lib) = cx
        .try_global::<dr_shell::Services>()
        .and_then(|s| s.library.clone())
    else {
        return;
    };
    let suggested = dr_export::relational_markdown::relational_markdown_filename(SystemTime::now());
    let prompt = dr_ui::files::choose_new(&start_dir(), Some(&suggested), cx);
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(to))) = prompt.await else {
            return;
        };
        let to = to.or_extension("zip");
        let path = to.path().to_owned();
        let dialog = cx.update(|cx| {
            let working = dr_shell::Strings::get(cx).t(k::EXPORTING).to_owned();
            TransferDialog::show(
                State::Working {
                    title: k::EXPORT_ALL,
                    name: working,
                    progress: None,
                },
                cx,
            )
        });
        let result = cx
            .background_executor()
            .spawn(async move {
                let out = dr_export::relational_markdown::export_all_to_zip(
                    &lib,
                    &path,
                    SystemTime::now(),
                )?;
                let left_out = match out.unreadable.as_slice() {
                    [] => Vec::new(),
                    docs => names_of(&lib, docs, &book_names(&lib)),
                };
                Ok::<_, dr_export::ExportError>((out, left_out))
            })
            .await;
        if result.is_ok() && !cx.update(|cx| to.finish(cx)).await {
            dialog.update(cx, |d, cx| d.done(cx));
            return;
        }
        cx.update(|cx| {
            dialog.update(cx, |d, cx| match result {
                Ok((summary, left_out)) => {
                    let mut text = d.i18n.fmt(k::EXPORT_DONE, &[("count", &summary.documents)]);
                    if !left_out.is_empty() {
                        text.push('\n');
                        text.push_str(&d.i18n.fmt(
                            keys::all_projects::transfer::UNREADABLE,
                            &[
                                ("count", &left_out.len()),
                                ("names", &few(&left_out, &d.i18n)),
                            ],
                        ));
                    }
                    d.set(
                        State::Done {
                            title: k::EXPORT_ALL,
                            text,
                        },
                        cx,
                    );
                }
                Err(error) => {
                    let text = d
                        .i18n
                        .fmt(k::EXPORT_FAILED, &[("error", &error.to_string())]);
                    d.set(
                        State::Failed {
                            title: k::EXPORT_ALL,
                            reason: k::EXPORT_FAILED,
                            text,
                        },
                        cx,
                    );
                }
            });
        });
    })
    .detach();
}
