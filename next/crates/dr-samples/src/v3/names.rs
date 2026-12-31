//! What a book the adapter writes calls the things the App made rather than
//! the author ([`MappingChoices::names`]).

use std::collections::BTreeMap;
use std::sync::LazyLock;

use dr_doc::v3::novel::{NovelRootEntries, novel_project_template_in};
use dr_model::v3::{EntryTemplate, ProjectTemplate};
use serde::Deserialize;

/// The levels and the relation only an adapted book has, as 0.1 calls them
/// (`leftSidebar.uncategorized`, `bottomTimeline.synthetic.unaffiliated`,
/// `relationTypes.genericAssociation.name`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdaptedNames {
    /// The level the author's 0.1 notes live under.
    pub text_materials: String,
    /// The storyline of chapters that are on none.
    pub unaffiliated: String,
    /// The category of elements without one.
    pub uncategorized: String,
    /// 0.1's one built-in relation.
    pub association: String,
}

static ADAPTED: LazyLock<BTreeMap<String, AdaptedNames>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("names.json")).expect("the adapted names are JSON")
});

impl AdaptedNames {
    /// In the interface language `locale`; simplified Chinese when it is
    /// `None` or a language there is no list for.
    pub fn of(locale: Option<&str>) -> Self {
        locale
            .and_then(|locale| ADAPTED.get(locale))
            .cloned()
            .unwrap_or_else(|| Self {
                text_materials: "文本素材".into(),
                unaffiliated: "未归属".into(),
                uncategorized: "未分类".into(),
                association: "关联".into(),
            })
    }
}

/// Everything the App names in a book.
pub(crate) struct Names {
    /// The writing project template: its entries, view, templates and words
    /// to the Agent.
    pub novel: ProjectTemplate,
    pub adapted: AdaptedNames,
}

impl Names {
    pub fn of(ids: &NovelRootEntries, locale: Option<&str>) -> Self {
        Self {
            novel: novel_project_template_in(ids, locale.unwrap_or("zh-CN")),
            adapted: AdaptedNames::of(locale),
        }
    }

    pub fn templates(&self) -> Vec<EntryTemplate> {
        self.novel.templates.clone()
    }

    /// The title of the top-level entry of `template`.
    pub fn root(&self, template: &str) -> &str {
        let of_it = |e: &&dr_model::v3::ProjectSeedEntry| {
            e.parent.is_none() && e.template.as_ref().is_some_and(|t| t.as_str() == template)
        };
        let entry = self.novel.entries.iter().find(of_it);
        &entry.expect("a root of the writing template").title
    }
}
