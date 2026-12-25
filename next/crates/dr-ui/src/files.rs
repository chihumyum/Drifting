//! The system's file panels: [`choose`] files to read, [`choose_new`] where
//! to write one. Every view asks through here, not through GPUI.
//!
//! A platform can have none: GPUI's iOS side answers both with an error, at
//! once. Its app says so at start ([`set_missing`]); from then on nothing is
//! asked of the system, the author is told what cannot be done, and the view
//! hears what it hears when a panel is cancelled.

use std::path::{Path, PathBuf};

use futures::channel::oneshot;
use gpui::{App, Global, PathPromptOptions};

/// A panel the platform does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// Files or folders to read.
    Open,
    /// A place to write a file.
    Save,
}

struct Missing(fn(Panel, &mut App));

impl Global for Missing {}

/// This platform has no file panels: `say` tells the author, each time one
/// is asked for.
pub fn set_missing(say: fn(Panel, &mut App), cx: &mut App) {
    cx.set_global(Missing(say));
}

/// Whether a panel was asked for in vain; the author has been told.
fn missing(panel: Panel, cx: &mut App) -> bool {
    let Some(say) = cx.try_global::<Missing>().map(|m| m.0) else {
        return false;
    };
    say(panel, cx);
    true
}

fn cancelled<T>() -> oneshot::Receiver<anyhow::Result<Option<T>>> {
    let (tx, rx) = oneshot::channel();
    tx.send(Ok(None)).ok();
    rx
}

/// [`App::prompt_for_paths`], where there is one.
pub fn choose(
    options: PathPromptOptions,
    cx: &mut App,
) -> oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
    if missing(Panel::Open, cx) {
        return cancelled();
    }
    cx.prompt_for_paths(options)
}

/// [`App::prompt_for_new_path`], where there is one.
pub fn choose_new(
    directory: &Path,
    suggested_name: Option<&str>,
    cx: &mut App,
) -> oneshot::Receiver<anyhow::Result<Option<PathBuf>>> {
    if missing(Panel::Save, cx) {
        return cancelled();
    }
    cx.prompt_for_new_path(directory, suggested_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[derive(Default)]
    struct Said(Vec<Panel>);

    impl Global for Said {}

    #[gpui::test]
    async fn without_panels_the_author_is_told_and_the_view_hears_a_cancel(
        cx: &mut TestAppContext,
    ) {
        let (chosen, new) = cx.update(|cx| {
            cx.set_global(Said::default());
            set_missing(|panel, cx| cx.global_mut::<Said>().0.push(panel), cx);
            let options = PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: None,
            };
            (
                choose(options, cx),
                choose_new(Path::new("/"), Some("a.epub"), cx),
            )
        });
        assert_eq!(chosen.await.unwrap().unwrap(), None);
        assert_eq!(new.await.unwrap().unwrap(), None);
        cx.update(|cx| assert_eq!(cx.global::<Said>().0, [Panel::Open, Panel::Save]));
        assert!(!cx.did_prompt_for_new_path());
    }

    #[gpui::test]
    async fn with_panels_the_system_is_asked(cx: &mut TestAppContext) {
        let new = cx.update(|cx| choose_new(Path::new("/"), Some("a.epub"), cx));
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|dir| Some(dir.join("a.epub")));
        assert_eq!(new.await.unwrap().unwrap(), Some("/a.epub".into()));
    }
}
