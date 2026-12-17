//! What can be done to a page, listed once: the ⋯ menu in the paper's
//! corner and the page's hover card in the sidebar both show this list (the
//! 0.1 client's `getMenuItems`, behind its ⋯ menu and its hover cards).
//!
//! In order: the rows modules add ([`crate::pages::add_page_menu`]; on an
//! entry's page 「写批注」 first); on an entry's page what its hover card
//! does ([`crate::v3::card::rows`], 2026-12-06), less 「打开」; 历史快照… on a
//! material's prose; last, what deletes (an entry's 「放进最近删除」, the
//! modules' dangerous rows). The card's status values come as a section
//! under the status field's name (2026-12-17, the author: 「写作状态放三点
//! 按钮和悬停卡里可改」). Share and export went to the avatar menu, a
//! chapter's storylines to 「归属到」.

use std::rc::Rc;

use dr_i18n::keys;
use dr_ui::sand::Icon;
use gpui::{App, Entity, SharedString};

use super::Workspace;
use crate::nav::Target;
use crate::pages::{PageMenuHost, PageMenuItem, PageMenuSection};
use crate::strings::t;

fn row(
    id: &str,
    icon: Icon,
    label: SharedString,
    run: impl Fn(&mut gpui::Window, &mut App) + 'static,
) -> PageMenuItem {
    PageMenuItem {
        id: id.to_owned().into(),
        icon: icon.into(),
        label,
        checked: false,
        danger: false,
        run: Rc::new(run),
    }
}

/// Everything the page showing `target` offers, in sections; the last one
/// holds only dangerous rows. Empty for a page with no prose (Home).
pub fn page_actions(
    ws: &Entity<Workspace>,
    host: &PageMenuHost,
    target: &Target,
    cx: &App,
) -> Vec<PageMenuSection> {
    let mut sections = Vec::new();
    // The modules' rows; what deletes waits for the end.
    let mut dangerous = Vec::new();
    for section in crate::pages::menu_for(target, host, cx) {
        let (danger, plain): (Vec<_>, Vec<_>) =
            section.items.into_iter().partition(|item| item.danger);
        dangerous.extend(danger);
        if !plain.is_empty() {
            sections.push(PageMenuSection {
                title: section.title,
                items: plain,
            });
        }
    }
    // An entry's page lists what its hover card does (the 0.1 client's ⋯
    // and hover cards read one list, `getMenuItems`, and so did this menu
    // until the switch to v3 left an entry's with the modules' rows alone:
    // 2026-12-06, the author: 「现在entry 编辑器里面的右下三点按钮怎么只有一
    // 个操作？删除都不行了？」). Each once: not the card's 「打开」 (this is
    // its page), nor a row the page's own rows above already are (the
    // rows the card leads with, 「写批注」); a row with nothing to do here
    // (no other template to change to) is left out.
    let mut entry_danger = Vec::new();
    if let Target::Entry { id, .. } = target
        && host
            .book
            .v3()
            .is_some_and(|v| v.entry(id.as_str()).is_some())
    {
        let mut listed: Vec<SharedString> = crate::v3::entry_card_rows(target, host, cx)
            .lead
            .into_iter()
            .flat_map(|s| s.items)
            .map(|i| i.id)
            .collect();
        listed.extend(
            sections
                .iter()
                .flat_map(|s| s.items.iter())
                .chain(dangerous.iter())
                .map(|i| i.id.clone()),
        );
        let mut items = Vec::new();
        let mut choice: Option<PageMenuSection> = None;
        for card_row in crate::v3::card::rows(target, host, &Default::default(), cx) {
            if card_row.id.as_ref() == crate::v3::card::OPEN || listed.contains(&card_row.id) {
                continue;
            }
            let Some(run) = card_row.run else {
                continue;
            };
            let item = PageMenuItem {
                id: card_row.id,
                icon: card_row.icon,
                label: card_row.label,
                checked: card_row.checked,
                danger: card_row.danger,
                run,
            };
            if item.danger {
                entry_danger.push(item);
            } else if let Some(name) = card_row.choice {
                choice
                    .get_or_insert_with(|| PageMenuSection {
                        title: Some(name),
                        items: Vec::new(),
                    })
                    .items
                    .push(item);
            } else {
                items.push(item);
            }
        }
        if !items.is_empty() {
            sections.push(PageMenuSection { title: None, items });
        }
        sections.extend(choice);
    }
    dangerous.splice(0..0, entry_danger);
    if matches!(target, Target::Material(_))
        && let Some(doc) = crate::book::doc_of(target)
    {
        let name = super::title_of(&host.book, target, cx).to_string();
        let ws = ws.clone();
        sections.push(PageMenuSection {
            title: None,
            items: vec![row(
                "page-history",
                Icon::Rotate,
                t(cx, keys::right_sidebar::stats::SNAPSHOT_BUTTON),
                move |window, cx| {
                    ws.update(cx, |ws, cx| ws.open_history(doc.clone(), &name, window, cx));
                },
            )],
        });
    }
    if !dangerous.is_empty() {
        sections.push(PageMenuSection {
            title: None,
            items: dangerous,
        });
    }
    sections
}

/// `sections` with a module's own rows (a hover card's, M14): `lead` first,
/// `before_danger` before the dangerous rows, which stay last.
pub(crate) fn with_rows(
    mut sections: Vec<PageMenuSection>,
    rows: &crate::pages::CardRows,
) -> Vec<PageMenuSection> {
    let dangerous = sections
        .last()
        .is_some_and(|s| !s.items.is_empty() && s.items.iter().all(|i| i.danger));
    let at = sections.len() - usize::from(dangerous);
    let kept = |list: &[PageMenuSection]| -> Vec<PageMenuSection> {
        list.iter()
            .filter(|s| !s.items.is_empty())
            .cloned()
            .collect()
    };
    sections.splice(at..at, kept(&rows.before_danger));
    sections.splice(0..0, kept(&rows.lead));
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(ids: &[(&str, bool)]) -> PageMenuSection {
        PageMenuSection {
            title: None,
            items: ids
                .iter()
                .map(|&(id, danger)| PageMenuItem {
                    danger,
                    ..row(id, Icon::More, id.to_owned().into(), |_, _| {})
                })
                .collect(),
        }
    }

    fn ids(sections: &[PageMenuSection]) -> Vec<Vec<String>> {
        sections
            .iter()
            .map(|s| s.items.iter().map(|i| i.id.to_string()).collect())
            .collect()
    }

    #[test]
    fn a_modules_rows_go_before_what_deletes() {
        let page = vec![
            section(&[("share", false)]),
            section(&[("history", false)]),
            section(&[("trash", true)]),
        ];
        let rows = crate::pages::CardRows {
            lead: vec![section(&[("new-chapter", false)])],
            before_danger: vec![section(&[("to-unaffiliated", false)]), section(&[])],
        };
        assert_eq!(
            ids(&with_rows(page, &rows)),
            [
                vec!["new-chapter"],
                vec!["share"],
                vec!["history"],
                vec!["to-unaffiliated"],
                vec!["trash"]
            ]
        );
        // Nothing dangerous: at the end.
        let page = vec![section(&[("history", false)])];
        assert_eq!(
            ids(&with_rows(page, &rows)),
            [
                vec!["new-chapter"],
                vec!["history"],
                vec!["to-unaffiliated"]
            ]
        );
    }
}
