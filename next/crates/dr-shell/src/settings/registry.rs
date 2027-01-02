//! The settings registry: every setting once, declared.
//!
//! The 0.1 client kept settings in four kinds of storage and searched them
//! by scraping DOM text (simplifications.md, 「设置散在四类存储」). Here each
//! setting is one [`SettingDef`]: its key, type, default, scope, section,
//! strings and search terms. The settings panel, the search, the store's
//! validation (and later preference sync and the 0.1 import mapping) are
//! all read from [`REGISTRY`].
//!
//! Dead settings of the 0.1 client are not carried over: ⌘S, the options of
//! retired features, the mobile-only rails.

use dr_i18n::{Key, keys};
use serde_json::Value;

/// Where a value lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// This device only (interface text size, crash reports).
    Device,
    /// The author's preferences, which follow the account once preference
    /// sync (M37) reads them; stored locally until then.
    Account,
    /// One book's local preference.
    Book,
}

/// The settings panel's sections, in rail order (M08's first batch + M35 Account).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Account,
    Appearance,
    Editor,
    Language,
    Keys,
    Models,
    Agent,
    /// Skill: the imported Skills, and which are on in the open book
    /// (`docs/rust-rewrite/skills.md` §5).
    Skill,
    /// 本地数据: what stays on this machine and what leaves it (the 0.1
    /// client's local-data page, with its privacy rows).
    LocalData,
    /// 关于 Drifting: version, credits and licences, contact.
    About,
}

impl Section {
    pub const ALL: [Section; 10] = [
        Section::Account,
        Section::Appearance,
        Section::Editor,
        Section::Language,
        Section::Keys,
        Section::Models,
        Section::Agent,
        Section::Skill,
        Section::LocalData,
        Section::About,
    ];

    pub fn label(self) -> Key {
        match self {
            Section::Account => keys::settings::rail::ACCOUNT,
            Section::Appearance => keys::settings::rail::APPEARANCE,
            Section::Editor => keys::settings::rail::EDITOR,
            Section::Language => keys::settings::rail::LANGUAGE,
            Section::Keys => keys::settings::rail::KEYS,
            Section::Models => keys::settings::rail::MODELS,
            Section::Agent => keys::v3_settings::RAIL_AGENT,
            Section::Skill => keys::skills::TITLE,
            Section::LocalData => keys::settings::sync::LOCAL_DATA,
            Section::About => keys::settings::rail::ABOUT_APP,
        }
    }

    /// The rail group a section sits under (`settings.groups.*`).
    pub fn group(self) -> Key {
        match self {
            Section::Account => keys::settings::groups::ACCOUNT,
            Section::Appearance | Section::Editor | Section::Language | Section::Keys => {
                keys::settings::groups::PREFERENCES
            }
            Section::LocalData => keys::settings::groups::CONTROL,
            Section::Models | Section::Agent | Section::Skill => {
                keys::settings::groups::INTELLIGENCE
            }
            Section::About => keys::settings::groups::ABOUT,
        }
    }

    /// Whether it is there for the Agent alone: its models, itself, its
    /// Skills.
    pub fn is_the_agents(self) -> bool {
        self.group() == keys::settings::groups::INTELLIGENCE
    }

    pub fn slug(self) -> &'static str {
        match self {
            Section::Account => "account",
            Section::Appearance => "appearance",
            Section::Editor => "editor",
            Section::Language => "language",
            Section::Keys => "keys",
            Section::Models => "models",
            Section::Agent => "agent",
            Section::Skill => "skill",
            Section::LocalData => "local-data",
            Section::About => "about",
        }
    }
}

/// What a row that is not a stored setting does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    /// Opens a page in the browser (the button's words).
    Open { url: &'static str, button: Key },
    /// Copies the de-identified diagnostics summary.
    CopyDiagnostics,
    /// Shows the version, channel, engine and platform.
    Version,
    /// Opens the feedback dialog (F7's, [`crate::actions::SendFeedback`]).
    Feedback,
    /// 检查更新, and what the last check found (M42's, through
    /// [`super::set_updates_row`]); left out when no updater is installed.
    Updates,
    /// Backs the library up ([`crate::actions::BackupLibrary`]).
    Backup,
    /// Restores the library from a backup ([`crate::actions::RestoreLibrary`]);
    /// beside it, 「打开恢复前副本」 opens the folder the copies saved
    /// before each restore are kept in (as the 0.1 client did).
    Restore,
    /// Exports every live project as a relational Markdown ZIP archive
    /// ([`crate::actions::ExportAllRelationalMarkdown`]).
    ExportAllMarkdown,
    /// Opens document import into the active project ([`crate::actions::ImportDocuments`]).
    ImportFiles,
    /// Displays the bundled and user font credits in About.
    FontsCredit,
    /// 重新显示 the workspace tour (M24); only when the app has one.
    ReplayGuides,
    /// A registered module owns the control; metadata remains in this registry.
    Module,
}

/// A row of the panel that is not a stored setting: a link, an action, a
/// read-only value. Searched like the settings (label and description).
#[derive(Clone, Copy, Debug)]
pub struct InfoRow {
    pub id: &'static str,
    pub section: Section,
    /// The heading it sits under.
    pub group: Option<Key>,
    pub label: Key,
    pub description: Option<Key>,
    pub action: RowAction,
}

/// What the buttons on the row `id` say, which the search finds it by.
pub fn button_words(id: &str) -> &'static [Key] {
    use keys::settings::{
        about, account, agent::extensions, agent_usage, appearance, hosted, privacy, sync,
    };
    match id {
        "account.hosted" => &[
            hosted::SIGN_IN,
            hosted::DISCONNECT,
            hosted::SYNC_NOW,
            hosted::CHANGE_PASSWORD,
            keys::auth::deletion::OPEN,
        ],
        "agent.history" => &[agent_usage::CLEAR_HISTORY, agent_usage::DELETE_CONVERSATION],
        "agent.extensions" => &[extensions::ADD, extensions::RECONNECT, extensions::REVOKE],
        "skill.library" => &[keys::skills::IMPORT, keys::skills::EXPORT],
        "local.backup" => &[sync::backup::EXPORT_BUTTON],
        "local.restore" => &[sync::backup::RESTORE_BUTTON],
        "local.export_all_markdown" => &[account::EXPORT_ALL_BTN],
        "local.import_files" => &[sync::SELECT_FILE],
        "local.diagnostics" => &[privacy::COPY_DIAGNOSTICS],
        "appearance.replay_guides" => &[appearance::REPLAY_GUIDES_ACTION],
        "about.feedback" => &[about::FEEDBACK],
        _ => &[],
    }
}

/// The 0.1 client's links (ControlSettingsPanels.tsx, lib/config.ts).
pub const REPO_URL: &str = "https://github.com/chihumyum/Drifting";
pub const SUPPORT_URL: &str = "https://drifting.cc/support";
pub const SUPPORT_EMAIL: &str = "support@drifting.cc";

/// The service's consumer terms (0.1's `VITE_TERMS_URL`), given only by the
/// build that turns Hosted on (`DRIFTING_TERMS_URL`): a build without them
/// has no terms row on the consent line's card.
pub fn terms_url() -> Option<&'static str> {
    option_env!("DRIFTING_TERMS_URL").filter(|url| !url.trim().is_empty())
}

/// The privacy policy (0.1's `VITE_PRIVACY_URL`): the build's
/// `DRIFTING_PRIVACY_URL`, or the repository's `PRIVACY.md`.
pub fn privacy_url() -> &'static str {
    option_env!("DRIFTING_PRIVACY_URL")
        .filter(|url| !url.trim().is_empty())
        .unwrap_or("https://github.com/chihumyum/Drifting/blob/main/PRIVACY.md")
}

/// Every [`InfoRow`], in panel order.
pub static INFO_ROWS: &[InfoRow] = &[
    InfoRow {
        id: "account.hosted",
        section: Section::Account,
        group: None,
        label: keys::settings::hosted::TITLE,
        description: Some(keys::settings::hosted::DESCRIPTION),
        action: RowAction::Module,
    },
    InfoRow {
        id: "models.chatgpt",
        section: Section::Models,
        group: None,
        label: keys::settings::codex_subscription::NAME,
        description: Some(keys::v3_settings::PROVIDER_OPENAI_CODEX),
        action: RowAction::Module,
    },
    InfoRow {
        id: "models.deepseek",
        section: Section::Models,
        group: None,
        label: keys::v3_settings::PROVIDER_DEEPSEEK,
        description: None,
        action: RowAction::Module,
    },
    InfoRow {
        id: "models.anthropic",
        section: Section::Models,
        group: None,
        label: keys::v3_settings::PROVIDER_ANTHROPIC,
        description: None,
        action: RowAction::Module,
    },
    InfoRow {
        id: "models.openai",
        section: Section::Models,
        group: None,
        label: keys::v3_settings::PROVIDER_OPENAI,
        description: None,
        action: RowAction::Module,
    },
    // 「自定义服务」: Ollama, LM Studio, llama.cpp … on this computer or the
    // local network, or an OpenAI-compatible service on the internet.
    InfoRow {
        id: "models.local",
        section: Section::Models,
        group: None,
        label: keys::v3_settings::local_models::NAME,
        description: None,
        action: RowAction::Module,
    },
    InfoRow {
        id: "agent.onboarding",
        section: Section::Agent,
        group: None,
        label: keys::settings::agent::REPLAY_ONBOARDING,
        description: Some(keys::settings::agent::CHAT_CONFIG_DESC),
        action: RowAction::Module,
    },
    InfoRow {
        id: "agent.usage",
        section: Section::Agent,
        group: None,
        label: keys::settings::agent_usage::USAGE,
        description: Some(keys::settings::agent_usage::USAGE_DESC),
        action: RowAction::Module,
    },
    InfoRow {
        id: "agent.history",
        section: Section::Agent,
        group: None,
        label: keys::settings::agent_usage::HISTORY,
        description: Some(keys::agent_history::DESC),
        action: RowAction::Module,
    },
    InfoRow {
        id: "agent.memory",
        section: Section::Agent,
        group: None,
        label: keys::settings::agent_memory::TITLE,
        description: Some(keys::project_memory::DESC),
        action: RowAction::Module,
    },
    InfoRow {
        id: "agent.mcpAccess",
        section: Section::Agent,
        group: None,
        label: keys::settings::agent::mcp_access::TITLE,
        description: Some(keys::ai_consent::EXTERNAL_AGENTS),
        action: RowAction::Module,
    },
    InfoRow {
        id: "agent.extensions",
        section: Section::Agent,
        group: None,
        label: keys::settings::agent::extensions::TITLE,
        description: None,
        action: RowAction::Module,
    },
    // The imported Skills: one card the Skill view draws whole.
    InfoRow {
        id: "skill.library",
        section: Section::Skill,
        group: None,
        label: keys::skills::TITLE,
        description: None,
        action: RowAction::Module,
    },
    // At the top of 本地数据, as in the 0.1 client (LibraryBackupSettings).
    InfoRow {
        id: "local.backup",
        section: Section::LocalData,
        group: None,
        label: keys::settings::sync::backup::EXPORT_TITLE,
        description: Some(keys::settings::sync::backup::EXPORT_CONTENTS),
        action: RowAction::Backup,
    },
    InfoRow {
        id: "local.restore",
        section: Section::LocalData,
        group: None,
        label: keys::settings::sync::backup::RESTORE_TITLE,
        description: Some(keys::settings::sync::backup::RESTORE_DESC),
        action: RowAction::Restore,
    },
    InfoRow {
        id: "local.markdown_folder",
        section: Section::LocalData,
        group: None,
        label: keys::settings::sync::projection::TITLE,
        description: None,
        action: RowAction::Module,
    },
    InfoRow {
        id: "local.export_all_markdown",
        section: Section::LocalData,
        group: None,
        label: keys::settings::account::EXPORT_ALL,
        description: Some(keys::settings::account::EXPORT_ALL_DESC),
        action: RowAction::ExportAllMarkdown,
    },
    InfoRow {
        id: "local.import_files",
        section: Section::LocalData,
        group: None,
        label: keys::settings::sync::IMPORT_FILES,
        description: Some(keys::settings::sync::IMPORT_FILES_DESC),
        action: RowAction::ImportFiles,
    },
    InfoRow {
        id: "local.diagnostics",
        section: Section::LocalData,
        group: Some(keys::settings::privacy::DATA_USAGE),
        label: keys::settings::privacy::DIAGNOSTICS,
        description: Some(keys::settings::privacy::DIAGNOSTICS_DESC),
        action: RowAction::CopyDiagnostics,
    },
    InfoRow {
        id: "local.privacy_policy",
        section: Section::LocalData,
        group: Some(keys::settings::privacy::DATA_USAGE),
        label: keys::settings::privacy::FULL_POLICY,
        description: None,
        action: RowAction::Open {
            url: "https://github.com/chihumyum/Drifting/blob/main/PRIVACY.md",
            button: keys::settings::common::OPEN_IN_BROWSER,
        },
    },
    InfoRow {
        id: "appearance.replay_guides",
        section: Section::Appearance,
        group: Some(keys::settings::appearance::GUIDES),
        label: keys::settings::appearance::REPLAY_GUIDES,
        description: None,
        action: RowAction::ReplayGuides,
    },
    InfoRow {
        id: "about.version",
        section: Section::About,
        group: None,
        label: keys::settings::about::VERSION,
        description: None,
        action: RowAction::Version,
    },
    InfoRow {
        id: "about.update",
        section: Section::About,
        group: None,
        label: keys::settings::update::CHECK,
        description: None,
        action: RowAction::Updates,
    },
    InfoRow {
        id: "about.fonts",
        section: Section::About,
        group: Some(keys::settings::about::CREDITS),
        label: keys::settings::about::FONTS,
        description: None,
        action: RowAction::FontsCredit,
    },
    InfoRow {
        id: "about.open_source",
        section: Section::About,
        group: Some(keys::settings::about::CREDITS),
        label: keys::settings::about::OPEN_SOURCE,
        description: None,
        action: RowAction::Open {
            url: "https://github.com/chihumyum/Drifting/blob/main/THIRD_PARTY_NOTICES.md",
            button: keys::settings::about::VIEW_LIST,
        },
    },
    InfoRow {
        id: "about.source_code",
        section: Section::About,
        group: Some(keys::settings::about::CREDITS),
        label: keys::settings::about::SOURCE_CODE,
        description: Some(keys::settings::about::SOURCE_CODE_DESC),
        action: RowAction::Open {
            url: REPO_URL,
            button: keys::settings::about::VIEW_SOURCE,
        },
    },
    InfoRow {
        id: "about.license",
        section: Section::About,
        group: Some(keys::settings::about::CREDITS),
        label: keys::settings::about::LICENSE,
        description: Some(keys::settings::about::LICENSE_DESC),
        action: RowAction::Open {
            url: "https://github.com/chihumyum/Drifting/blob/main/LICENSE",
            button: keys::settings::about::VIEW_LICENSE,
        },
    },
    InfoRow {
        id: "about.known_issues",
        section: Section::About,
        group: Some(keys::settings::about::CREDITS),
        label: keys::settings::about::KNOWN_ISSUES,
        description: Some(keys::settings::about::KNOWN_ISSUES_DESC),
        action: RowAction::Open {
            url: "https://github.com/chihumyum/Drifting/blob/main/KNOWN_ISSUES.md",
            button: keys::settings::common::OPEN_IN_BROWSER,
        },
    },
    InfoRow {
        id: "about.support",
        section: Section::About,
        group: Some(keys::settings::about::CONTACT),
        label: keys::settings::about::SUPPORT,
        description: Some(keys::settings::about::SUPPORT_DESC),
        action: RowAction::Open {
            url: SUPPORT_URL,
            button: keys::settings::common::OPEN_IN_BROWSER,
        },
    },
    InfoRow {
        id: "about.feedback",
        section: Section::About,
        group: Some(keys::settings::about::CONTACT),
        label: keys::settings::about::SUBMIT_FEEDBACK,
        description: Some(keys::settings::about::SUBMIT_FEEDBACK_DESC),
        action: RowAction::Feedback,
    },
    InfoRow {
        id: "about.email",
        section: Section::About,
        group: Some(keys::settings::about::CONTACT),
        label: keys::settings::about::EMAIL_TEAM,
        description: None,
        action: RowAction::Open {
            url: "mailto:support@drifting.cc",
            button: keys::settings::about::WRITE_EMAIL,
        },
    },
];

/// The info rows of `section`, in panel order.
pub fn info_in(section: Section) -> impl Iterator<Item = &'static InfoRow> {
    INFO_ROWS.iter().filter(move |r| r.section == section)
}

/// One option of a choice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Opt {
    pub value: &'static str,
    pub label: Key,
}

/// The type of a value and the control that edits it (f5-ui.md,
/// 「给设置注册表用的控件约定」).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// The store validates this value; a module registers its richer control.
    Module(ModuleValue),
    /// `Switch`.
    Switch,
    /// `Segmented` with up to 4 options, `Select` beyond.
    Choice(&'static [Opt]),
    /// One of the nine interface languages (`Select`, native names).
    Locale,
    /// A bounded number. dr-ui has no `GlassSlider` yet; the panel steps it.
    Number {
        min: f64,
        max: f64,
        step: f64,
        unit: &'static str,
    },
    /// Optional `#rrggbb` hex colour (`Null` = theme default).
    OptionalColor,
    /// Free-form string (empty allowed; e.g. system/custom font family name).
    Text { max_bytes: usize },
    /// Map of entity link kind keys to `#rrggbb` colours.
    ColorMap(&'static [(&'static str, &'static str)]),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModuleValue {
    Choice(&'static [&'static str]),
    Text { max_bytes: usize },
    OptionalPositiveU32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Initial {
    Bool(bool),
    Unsigned(u32),
    Str(&'static str),
    Num(f64),
    Null,
    ColorMap(&'static [(&'static str, &'static str)]),
    /// Decided at run time (the interface language follows the system).
    Computed,
}

impl Initial {
    fn value(self) -> Value {
        match self {
            Initial::Unsigned(value) => Value::from(value),
            Initial::Bool(b) => Value::Bool(b),
            Initial::Str(s) => Value::from(s),
            Initial::Num(n) => Value::from(n),
            Initial::Null | Initial::Computed => Value::Null,
            Initial::ColorMap(pairs) => {
                let mut map = serde_json::Map::new();
                for (k, v) in pairs {
                    map.insert((*k).to_owned(), Value::from(*v));
                }
                Value::Object(map)
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SettingDef {
    /// Stable storage key, `section.name`.
    pub key: &'static str,
    pub kind: Kind,
    pub default: Initial,
    pub scope: Scope,
    pub section: Section,
    /// The heading inside the section it sits under, if any.
    pub group: Option<Key>,
    pub label: Key,
    pub description: Option<Key>,
    /// More words that find it (English and Chinese), beyond its strings.
    pub search: &'static [&'static str],
}

impl SettingDef {
    /// `value` if it is valid for this setting, else `None`.
    pub fn validate(&self, value: &Value) -> Option<Value> {
        match (self.kind, value) {
            (Kind::Module(ModuleValue::Choice(options)), Value::String(value)) => options
                .contains(&value.as_str())
                .then(|| Value::String(value.clone())),
            (Kind::Module(ModuleValue::Text { max_bytes }), Value::String(value)) => {
                (!value.trim().is_empty() && value.len() <= max_bytes)
                    .then(|| Value::String(value.clone()))
            }
            (Kind::Module(ModuleValue::OptionalPositiveU32), Value::Null) => Some(Value::Null),
            (Kind::Module(ModuleValue::OptionalPositiveU32), Value::Number(number)) => number
                .as_u64()
                .filter(|value| (1..=u32::MAX as u64).contains(value))
                .map(Value::from),
            (Kind::Switch, Value::Bool(_)) => Some(value.clone()),
            // Written before 「最小」, which looked the same, was taken out.
            (Kind::Choice(_), Value::String(s)) if self.key == TEXT_SIZE && s == "smallest" => {
                Some(Value::from("small"))
            }
            (Kind::Choice(options), Value::String(s)) => {
                options.iter().any(|o| o.value == s).then(|| value.clone())
            }
            (Kind::Locale, Value::String(s)) => {
                dr_i18n::Locale::match_tag(s).map(|l| Value::from(l.code()))
            }
            (Kind::Number { min, max, .. }, Value::Number(n)) => {
                let n = n.as_f64()?;
                n.is_finite().then(|| Value::from(n.clamp(min, max)))
            }
            (Kind::OptionalColor, Value::Null) => Some(Value::Null),
            (Kind::OptionalColor, Value::String(s)) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    Some(Value::Null)
                } else {
                    dr_ui::components::color::parse_hex(trimmed)
                        .map(|rgb| Value::from(dr_ui::components::color::hex(rgb)))
                }
            }
            (Kind::Text { max_bytes }, Value::String(s)) => {
                (s.len() <= max_bytes).then(|| Value::String(s.clone()))
            }
            (Kind::ColorMap(defaults), Value::Object(map)) => {
                let mut out = serde_json::Map::new();
                for (k, def_hex) in defaults {
                    let chosen = map
                        .get(*k)
                        .and_then(Value::as_str)
                        .and_then(dr_ui::components::color::parse_hex)
                        .map(dr_ui::components::color::hex)
                        .unwrap_or_else(|| (*def_hex).to_owned());
                    out.insert((*k).to_owned(), Value::String(chosen));
                }
                Some(Value::Object(out))
            }
            _ => None,
        }
    }

    /// The default as a value (`Null` for [`Initial::Computed`]).
    pub fn default_value(&self) -> Value {
        self.default.value()
    }
}

pub const THEME: &str = "appearance.theme";
pub const ACCENT_COLOR: &str = "appearance.accent_color";
pub const AGENT_EDIT_REVEAL_ANIMATION: &str = "appearance.agent_edit_reveal_animation";
pub const AGENT_PROVIDER: &str = "agent.provider";
pub const AGENT_MODEL: &str = "agent.model";
pub const AGENT_THINKING: &str = "agent.thinking";
pub const AGENT_MAX_MODEL_ROUNDS: &str = "agent.max_model_rounds";
/// 主动建议: whether the Agent looks at the latest changes and leaves
/// suggestion cards on Project Home. Every project, this device only.
pub const AGENT_PROACTIVE: &str = "agent.proactive_suggestions";
pub const TEXT_SIZE: &str = "appearance.interface_text_size";
/// 界面紧凑度 (r1206; the author: 「左栏各种cell整体spacing 有些宽松。出个设置
/// 选项，提供一档compact spacing」「左栏新设置选项叫UI 紧凑度，或者类似意思
/// 的」): the left column's room, standard or denser. This device only.
pub const DENSITY: &str = "appearance.interface_density";
/// 关闭动态效果: on, nothing moves whatever the system says; off, the
/// system's 减少动态效果 decides.
pub const REDUCE_MOTION: &str = "appearance.reduce_motion";
pub const UI_LOCALE: &str = "language.ui_locale";
pub const FONT_SOURCE: &str = "editor.font_source";
pub const FONT_FAMILY: &str = "editor.font_family";
pub const FONT_SIZE: &str = "editor.font_size";
pub const LINE_HEIGHT: &str = "editor.line_height";
pub const TEXT_WRAP: &str = "editor.text_wrap";
pub const PARAGRAPH_SPACING: &str = "editor.paragraph_spacing";
pub const PAGE_WIDTH: &str = "editor.page_width";
pub const PARAGRAPH_INDENT: &str = "editor.paragraph_indent";
pub const TAB_INDENT_WIDTH: &str = "editor.tab_indent_width";
pub const AUTO_IMMERSIVE: &str = "editor.auto_immersive";
pub const TYPEWRITER: &str = "editor.typewriter_mode";
pub const TYPEWRITER_POSITION: &str = "editor.typewriter_position";
pub const CARET_COLOR: &str = "editor.caret_color";
pub const JUSTIFY: &str = "editor.justify";
pub const AUTO_ENTITY_LINKS: &str = "editor.auto_entity_links";
pub const ENTITY_LINK_INTERACTIVE: &str = "editor.entity_link_interactive";
pub const COMMENT_MARKS_VISIBLE: &str = "editor.comment_marks_visible";
pub const ENTITY_LINK_COLOR_MODE: &str = "editor.entity_link_color_mode";
pub const ENTITY_LINK_HIGHLIGHT_MODE: &str = "editor.entity_link_highlight_mode";
pub const ENTITY_LINK_BAND_STYLE: &str = "editor.entity_link_band_style";
pub const ENTITY_LINK_KIND_COLORS: &str = "editor.entity_link_kind_colors";

/// What the prose is set in on a phone until the author sets it: 18 on 33,
/// 14 under a paragraph, justified. What is set by hand is one setting for
/// both shapes.
const PHONE_PROSE: [(&str, Initial); 4] = [
    (FONT_SIZE, Initial::Num(18.0)),
    (LINE_HEIGHT, Initial::Num(33.0 / 18.0)),
    (PARAGRAPH_SPACING, Initial::Num(14.0 / 18.0)),
    (JUSTIFY, Initial::Bool(true)),
];
/// H1, H2 and H3 on a phone, over the prose's size: 22, 20 and 19 over 18.
pub const PHONE_HEADINGS: [f32; 3] = [22.0 / 18.0, 20.0 / 18.0, 19.0 / 18.0];

/// `def`'s default on a phone, where it is not the same as a window's.
pub fn phone_default(def: &SettingDef) -> Option<Value> {
    PHONE_PROSE
        .iter()
        .find(|(key, _)| *key == def.key)
        .map(|(_, initial)| initial.value())
}
pub const CRASH_REPORTS: &str = "privacy.crash_reports";

pub const DEFAULT_LINK_KIND_COLORS: &[(&str, &str)] = &[
    ("element", "#8b72c6"),
    ("chapter", "#5b93c7"),
    ("drift", "#9b6baa"),
    ("patch", "#c28b43"),
    ("category", "#5f9b73"),
    ("storyline", "#4f9497"),
];

const FONT_SOURCES: &[Opt] = &[
    Opt {
        value: "system-serif",
        label: keys::settings::editor::FONT_SYSTEM_SERIF,
    },
    Opt {
        value: "system-sans",
        label: keys::settings::editor::FONT_SYSTEM_SANS,
    },
    Opt {
        value: "system-mono",
        label: keys::settings::editor::FONT_SYSTEM_MONO,
    },
    Opt {
        value: "system",
        label: keys::settings::editor::FONT_SYSTEM_CUSTOM,
    },
    Opt {
        value: "custom",
        label: keys::settings::editor::FONT_IMPORT,
    },
];

const TEXT_WRAPS: &[Opt] = &[
    Opt {
        value: "stable",
        label: keys::settings::editor::TEXT_WRAP_STABLE,
    },
    Opt {
        value: "pretty",
        label: keys::settings::editor::TEXT_WRAP_PRETTY,
    },
];

const LINK_COLOR_MODES: &[Opt] = &[
    Opt {
        value: "contextual",
        label: keys::settings::editor::ENTITY_LINK_STYLE_CONTEXTUAL,
    },
    Opt {
        value: "kind",
        label: keys::settings::editor::ENTITY_LINK_STYLE_KIND,
    },
    Opt {
        value: "hover",
        label: keys::settings::editor::ENTITY_LINK_STYLE_HOVER,
    },
    Opt {
        value: "prose",
        label: keys::settings::editor::ENTITY_LINK_STYLE_PROSE,
    },
];

const LINK_HIGHLIGHT_MODES: &[Opt] = &[
    Opt {
        value: "both",
        label: keys::settings::editor::ENTITY_LINK_HIGHLIGHT_BOTH,
    },
    Opt {
        value: "band",
        label: keys::settings::editor::ENTITY_LINK_HIGHLIGHT_BAND,
    },
    Opt {
        value: "text",
        label: keys::settings::editor::ENTITY_LINK_HIGHLIGHT_TEXT,
    },
];

const LINK_BAND_STYLES: &[Opt] = &[
    Opt {
        value: "wash",
        label: keys::settings::editor::ENTITY_LINK_BAND_STYLE_WASH,
    },
    Opt {
        value: "dots",
        label: keys::settings::editor::ENTITY_LINK_BAND_STYLE_DOTS,
    },
];

const THEMES: &[Opt] = &[
    Opt {
        value: "system",
        label: keys::settings::appearance::SYSTEM,
    },
    Opt {
        value: "light",
        label: keys::settings::appearance::LIGHT,
    },
    Opt {
        value: "dark",
        label: keys::settings::appearance::DARK,
    },
];

const DENSITIES: &[Opt] = &[
    Opt {
        value: "standard",
        label: keys::settings::appearance::INTERFACE_DENSITY_STANDARD,
    },
    Opt {
        value: "dense",
        label: keys::settings::appearance::INTERFACE_DENSITY_DENSE,
    },
];

const TEXT_SIZES: &[Opt] = &[
    Opt {
        value: "small",
        label: keys::settings::appearance::INTERFACE_TEXT_SMALL,
    },
    Opt {
        value: "standard",
        label: keys::settings::appearance::INTERFACE_TEXT_STANDARD,
    },
    Opt {
        value: "large",
        label: keys::settings::appearance::INTERFACE_TEXT_LARGE,
    },
    Opt {
        value: "largest",
        label: keys::settings::appearance::INTERFACE_TEXT_LARGEST,
    },
];

const INDENTS: &[Opt] = &[
    Opt {
        value: "none",
        label: keys::settings::editor::INDENT_NONE,
    },
    Opt {
        value: "one",
        label: keys::settings::editor::INDENT_ONE,
    },
    Opt {
        value: "two",
        label: keys::settings::editor::INDENT_TWO,
    },
];

/// Every setting. Defaults are the 0.1 client's (`settings-store.ts`,
/// `EDITOR_STYLE_DEFAULTS`).
pub static REGISTRY: &[SettingDef] = &[
    SettingDef {
        key: AGENT_PROVIDER,
        kind: Kind::Module(ModuleValue::Choice(&[
            "deepseek",
            "anthropic",
            "openai",
            "openai-codex",
            // A local model server; which one is this device's memory.
            "local",
        ])),
        default: Initial::Str("deepseek"),
        scope: Scope::Account,
        section: Section::Agent,
        group: None,
        label: keys::settings::AGENT_PROVIDER,
        description: None,
        search: &["provider", "模型", "API"],
    },
    SettingDef {
        key: AGENT_MODEL,
        kind: Kind::Module(ModuleValue::Text { max_bytes: 1024 }),
        default: Initial::Str("deepseek-flash"),
        scope: Scope::Account,
        section: Section::Agent,
        group: None,
        label: keys::agent_panel::config::MODEL,
        description: None,
        search: &["model", "模型"],
    },
    SettingDef {
        key: AGENT_THINKING,
        kind: Kind::Module(ModuleValue::Choice(&[
            "off", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
        ])),
        default: Initial::Str("off"),
        scope: Scope::Account,
        section: Section::Agent,
        group: None,
        label: keys::agent_panel::config::EFFORT_LABEL,
        description: None,
        search: &["thinking", "reasoning", "思考", "推理"],
    },
    SettingDef {
        key: AGENT_MAX_MODEL_ROUNDS,
        kind: Kind::Module(ModuleValue::OptionalPositiveU32),
        default: Initial::Unsigned(50),
        scope: Scope::Account,
        section: Section::Agent,
        group: None,
        label: keys::settings::agent_limits::ITERATION_LABEL,
        description: Some(keys::settings::agent_limits::DESC),
        search: &["limit", "iterations", "上限", "迭代"],
    },
    // The last row of 智能 → Agent (HC, kernel-v5.md §15 #46).
    SettingDef {
        key: AGENT_PROACTIVE,
        kind: Kind::Switch,
        default: Initial::Bool(true),
        scope: Scope::Device,
        section: Section::Agent,
        group: None,
        label: keys::project_home::settings::PROACTIVE,
        description: None,
        search: &["proactive", "suggestions", "主动建议", "建议"],
    },
    SettingDef {
        key: THEME,
        kind: Kind::Choice(THEMES),
        default: Initial::Str("system"),
        scope: Scope::Account,
        section: Section::Appearance,
        group: None,
        label: keys::settings::appearance::THEME,
        description: Some(keys::settings::appearance::THEME_DESC),
        search: &["dark mode", "light", "theme", "深色", "浅色", "夜间"],
    },
    SettingDef {
        key: ACCENT_COLOR,
        kind: Kind::OptionalColor,
        default: Initial::Null,
        scope: Scope::Account,
        section: Section::Appearance,
        group: Some(keys::settings::appearance::ACCENT),
        label: keys::settings::appearance::ACCENT_COLOR,
        description: Some(keys::settings::appearance::ACCENT_COLOR_DESC),
        search: &["accent", "color", "colour", "强调色", "主题色"],
    },
    SettingDef {
        key: TEXT_SIZE,
        kind: Kind::Choice(TEXT_SIZES),
        default: Initial::Str("standard"),
        scope: Scope::Device,
        section: Section::Appearance,
        group: None,
        label: keys::settings::appearance::INTERFACE_TEXT_SIZE,
        description: Some(keys::settings::appearance::INTERFACE_TEXT_SIZE_DESC),
        search: &["font size", "zoom", "字号", "字体大小"],
    },
    // Right after 界面字号, two choices, no description (the r1206
    // prototype, Q3 第 2 题).
    SettingDef {
        key: DENSITY,
        kind: Kind::Choice(DENSITIES),
        default: Initial::Str("standard"),
        scope: Scope::Device,
        section: Section::Appearance,
        group: None,
        label: keys::settings::appearance::INTERFACE_DENSITY,
        description: None,
        search: &[
            "density",
            "compact",
            "spacing",
            "dense",
            "紧凑",
            "紧凑度",
            "间距",
            "密度",
        ],
    },
    SettingDef {
        key: REDUCE_MOTION,
        kind: Kind::Switch,
        default: Initial::Bool(false),
        scope: Scope::Device,
        section: Section::Appearance,
        group: Some(keys::settings::appearance::ANIMATIONS),
        label: keys::settings::appearance::REDUCE_MOTION,
        description: None,
        search: &[
            "reduce motion",
            "animation",
            "motion",
            "减少动态效果",
            "动画",
            "动效",
        ],
    },
    SettingDef {
        key: AGENT_EDIT_REVEAL_ANIMATION,
        kind: Kind::Switch,
        default: Initial::Bool(true),
        scope: Scope::Account,
        section: Section::Appearance,
        group: Some(keys::settings::appearance::ANIMATIONS),
        label: keys::settings::appearance::AGENT_EDIT_REVEAL,
        description: Some(keys::settings::appearance::AGENT_EDIT_REVEAL_DESC),
        search: &["agent", "reveal", "animation", "显现", "动画"],
    },
    SettingDef {
        key: UI_LOCALE,
        kind: Kind::Locale,
        default: Initial::Computed,
        scope: Scope::Account,
        section: Section::Language,
        group: None,
        label: keys::settings::language::UI_LOCALE,
        description: Some(keys::settings::language::UI_LOCALE_DESC),
        search: &["language", "locale", "语言", "語言"],
    },
    SettingDef {
        key: FONT_SOURCE,
        kind: Kind::Choice(FONT_SOURCES),
        default: Initial::Str("system-serif"),
        scope: Scope::Device,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::FONT_SOURCE,
        description: Some(keys::settings::editor::FONT_SCOPE_DESC),
        search: &["font", "typeface", "serif", "sans", "custom", "字体"],
    },
    SettingDef {
        key: FONT_FAMILY,
        kind: Kind::Text { max_bytes: 256 },
        default: Initial::Str(""),
        scope: Scope::Device,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::FONT_SYSTEM_CUSTOM,
        description: None,
        search: &["font family", "system font", "ttf", "otf", "系统字体"],
    },
    SettingDef {
        key: FONT_SIZE,
        kind: Kind::Number {
            min: 12.0,
            max: 28.0,
            step: 1.0,
            unit: "px",
        },
        default: Initial::Num(17.0),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::FONT_SIZE,
        description: Some(keys::settings::editor::FONT_SIZE_DESC),
        search: &["font size", "字号"],
    },
    SettingDef {
        key: LINE_HEIGHT,
        kind: Kind::Number {
            min: 1.0,
            max: 2.0,
            step: 0.02,
            unit: "",
        },
        default: Initial::Num(1.5),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::LINE_HEIGHT,
        description: None,
        search: &["line height", "leading", "行距"],
    },
    SettingDef {
        key: PARAGRAPH_SPACING,
        kind: Kind::Number {
            min: 0.0,
            max: 2.5,
            step: 0.05,
            unit: "em",
        },
        default: Initial::Num(1.0),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::PARAGRAPH_SPACING,
        description: Some(keys::settings::editor::PARAGRAPH_SPACING_DESC),
        search: &["paragraph spacing", "段距"],
    },
    SettingDef {
        key: PAGE_WIDTH,
        kind: Kind::Number {
            min: 480.0,
            // dr-editor's `PAGE_WIDTH_MAX`: a big screen's middle column
            // (2026-12-06; it was 1280).
            max: 3840.0,
            step: 10.0,
            unit: "px",
        },
        default: Initial::Num(720.0),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::PAGE_WIDTH,
        description: Some(keys::settings::editor::PAGE_WIDTH_DESC),
        search: &["page width", "column", "稿纸", "版心"],
    },
    SettingDef {
        key: PARAGRAPH_INDENT,
        kind: Kind::Choice(INDENTS),
        default: Initial::Str("none"),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::INDENT,
        description: Some(keys::settings::editor::INDENT_DESC),
        search: &["indent", "首行缩进"],
    },
    SettingDef {
        key: TAB_INDENT_WIDTH,
        kind: Kind::Number {
            min: 1.0,
            max: 4.0,
            step: 1.0,
            unit: "",
        },
        default: Initial::Num(2.0),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::TAB_INDENT,
        description: Some(keys::settings::editor::TAB_INDENT_DESC),
        search: &["tab", "indent", "缩进"],
    },
    SettingDef {
        key: TEXT_WRAP,
        kind: Kind::Choice(TEXT_WRAPS),
        default: Initial::Str("stable"),
        scope: Scope::Device,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::TEXT_WRAP,
        description: Some(keys::settings::editor::TEXT_WRAP_DESC),
        search: &["wrap", "line break", "pretty", "换行", "排版"],
    },
    SettingDef {
        key: JUSTIFY,
        kind: Kind::Switch,
        default: Initial::Bool(false),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::TYPESETTING),
        label: keys::settings::editor::JUSTIFY,
        description: None,
        search: &["justify", "align", "对齐"],
    },
    SettingDef {
        key: AUTO_IMMERSIVE,
        kind: Kind::Switch,
        default: Initial::Bool(false),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::AUTO_IMMERSIVE,
        description: Some(keys::settings::editor::AUTO_IMMERSIVE_DESC),
        search: &["immersive", "focus", "专注"],
    },
    SettingDef {
        key: TYPEWRITER,
        kind: Kind::Switch,
        default: Initial::Bool(false),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::TYPEWRITER_MODE,
        description: Some(keys::settings::editor::TYPEWRITER_MODE_DESC),
        search: &["typewriter", "scroll"],
    },
    SettingDef {
        key: TYPEWRITER_POSITION,
        kind: Kind::Number {
            min: 25.0,
            max: 75.0,
            step: 1.0,
            unit: "%",
        },
        default: Initial::Num(50.0),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::TYPEWRITER_POSITION,
        description: Some(keys::settings::editor::TYPEWRITER_POSITION_DESC),
        search: &["typewriter", "caret line"],
    },
    SettingDef {
        key: CARET_COLOR,
        kind: Kind::OptionalColor,
        default: Initial::Null,
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::CARET_COLOR,
        description: Some(keys::settings::editor::CARET_COLOR_DESC),
        search: &["caret", "cursor", "color", "光标", "颜色"],
    },
    SettingDef {
        key: AUTO_ENTITY_LINKS,
        kind: Kind::Switch,
        default: Initial::Bool(true),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::AUTO_ELEMENT_LINK,
        description: Some(keys::settings::editor::AUTO_ELEMENT_LINK_DESC),
        search: &["link", "entity", "element", "链接"],
    },
    SettingDef {
        key: ENTITY_LINK_INTERACTIVE,
        kind: Kind::Switch,
        default: Initial::Bool(true),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::shell_ui::TOGGLE_ENTITY_LINKS,
        description: None,
        search: &["link", "interactive", "hover", "要素链接", "链接"],
    },
    SettingDef {
        key: COMMENT_MARKS_VISIBLE,
        kind: Kind::Switch,
        default: Initial::Bool(true),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::shell_ui::TOGGLE_COMMENT_MARKS,
        description: None,
        search: &["comment", "review", "marks", "批注", "审阅"],
    },
    SettingDef {
        key: ENTITY_LINK_COLOR_MODE,
        kind: Kind::Choice(LINK_COLOR_MODES),
        default: Initial::Str("contextual"),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::ENTITY_LINK_STYLE,
        description: Some(keys::settings::editor::ENTITY_LINK_STYLE_DESC),
        search: &[
            "entity link",
            "color mode",
            "contextual",
            "kind",
            "链接颜色",
        ],
    },
    SettingDef {
        key: ENTITY_LINK_HIGHLIGHT_MODE,
        kind: Kind::Choice(LINK_HIGHLIGHT_MODES),
        default: Initial::Str("both"),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::ENTITY_LINK_HIGHLIGHT,
        description: Some(keys::settings::editor::ENTITY_LINK_HIGHLIGHT_DESC),
        search: &["entity link", "highlight", "band", "text", "高亮"],
    },
    SettingDef {
        key: ENTITY_LINK_BAND_STYLE,
        kind: Kind::Choice(LINK_BAND_STYLES),
        default: Initial::Str("wash"),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::ENTITY_LINK_BAND_STYLE,
        description: Some(keys::settings::editor::ENTITY_LINK_BAND_STYLE_DESC),
        search: &["entity link", "band", "wash", "dots", "色带", "细点"],
    },
    SettingDef {
        key: ENTITY_LINK_KIND_COLORS,
        kind: Kind::ColorMap(DEFAULT_LINK_KIND_COLORS),
        default: Initial::ColorMap(DEFAULT_LINK_KIND_COLORS),
        scope: Scope::Account,
        section: Section::Editor,
        group: Some(keys::settings::editor::FLOW),
        label: keys::settings::editor::ENTITY_LINK_STYLE_KIND,
        description: None,
        search: &["entity link", "kind colors", "palette", "类型配色"],
    },
    SettingDef {
        key: CRASH_REPORTS,
        kind: Kind::Switch,
        // The 0.1 client: on, and said so on first launch.
        default: Initial::Bool(true),
        scope: Scope::Device,
        section: Section::LocalData,
        group: Some(keys::settings::privacy::DATA_USAGE),
        label: keys::settings::privacy::CRASH_LOGS,
        description: Some(keys::settings::privacy::CRASH_REPORTS_DESC),
        search: &["crash", "sentry", "diagnostics", "崩溃", "故障"],
    },
];

pub fn find(key: &str) -> Option<&'static SettingDef> {
    REGISTRY.iter().find(|d| d.key == key)
}

pub fn in_section(section: Section) -> impl Iterator<Item = &'static SettingDef> {
    REGISTRY.iter().filter(move |d| d.section == section)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_defaults_valid() {
        for (i, def) in REGISTRY.iter().enumerate() {
            assert!(
                REGISTRY[..i].iter().all(|d| d.key != def.key),
                "{} twice",
                def.key
            );
            // A stored key keeps its name when its row moves: the crash
            // reports switch was 隐私's before 本地数据 took it in.
            let prefix = match def.section {
                Section::LocalData => "privacy",
                other => other.slug(),
            };
            assert!(
                def.key.starts_with(prefix),
                "{} is under its section",
                def.key
            );
            if def.default != Initial::Computed {
                assert_eq!(
                    def.validate(&def.default_value()),
                    Some(def.default_value()),
                    "{}",
                    def.key
                );
            }
        }
    }

    #[test]
    fn values_are_checked_against_their_kind() {
        let theme = find(THEME).unwrap();
        assert!(theme.validate(&Value::from("sepia")).is_none());
        assert!(theme.validate(&Value::from(true)).is_none());
        let size = find(FONT_SIZE).unwrap();
        assert_eq!(size.validate(&Value::from(99)), Some(Value::from(28.0)));
        assert_eq!(size.validate(&Value::from(16.5)), Some(Value::from(16.5)));
        let locale = find(UI_LOCALE).unwrap();
        assert_eq!(
            locale.validate(&Value::from("zh-Hant-TW")),
            Some(Value::from("zh-TW"))
        );
        assert!(locale.validate(&Value::from("ru")).is_none());
        // SET-014: 「最小」 was 「较小」 under another name.
        let text = find(TEXT_SIZE).unwrap();
        assert_eq!(
            text.validate(&Value::from("smallest")),
            Some(Value::from("small"))
        );
        assert!(matches!(text.kind, Kind::Choice(sizes) if sizes.len() == 4));
    }

    #[test]
    fn backup_and_restore_open_the_local_data_section() {
        let rows: Vec<&str> = info_in(Section::LocalData).map(|r| r.id).collect();
        assert_eq!(&rows[..2], ["local.backup", "local.restore"]);
        for row in info_in(Section::LocalData).take(2) {
            assert!(row.group.is_none(), "{}: under no heading", row.id);
        }
        assert_eq!(
            INFO_ROWS
                .iter()
                .filter(|r| matches!(r.action, RowAction::Backup | RowAction::Restore))
                .count(),
            2
        );
    }

    #[test]
    fn chinese_settings_use_localized_agent_name_without_english_general_agent() {
        use dr_i18n::{I18n, Locale, Platform};
        let zh = I18n::new(Locale::ZhCn, Platform::Mac);
        let en = I18n::new(Locale::En, Platform::Mac);
        assert_eq!(zh.t(Section::Agent.label()), "Agent");
        assert_eq!(en.t(Section::Agent.label()), "Agent");
        assert_eq!(zh.t(crate::workspace::RightTab::Companion.label()), "Agent");
        assert_eq!(en.t(crate::workspace::RightTab::Companion.label()), "Agent");
        for section in Section::ALL {
            assert!(
                !zh.t(section.label()).contains("General Agent")
                    && !zh.t(section.label()).contains("帮手"),
                "section {:?} leaked legacy Agent label in zh-CN",
                section
            );
            assert!(
                !zh.t(section.group()).contains("General Agent"),
                "section group {:?} leaked General Agent in zh-CN",
                section
            );
        }
        for row in INFO_ROWS {
            assert!(
                !zh.t(row.label).contains("General Agent"),
                "info row {} label leaked General Agent in zh-CN",
                row.id
            );
            if let Some(desc) = row.description {
                assert!(
                    !zh.t(desc).contains("General Agent"),
                    "info row {} description leaked General Agent in zh-CN",
                    row.id
                );
            }
        }
        for def in REGISTRY {
            assert!(
                !zh.t(def.label).contains("General Agent"),
                "setting {} label leaked General Agent in zh-CN",
                def.key
            );
            if let Some(desc) = def.description {
                assert!(
                    !zh.t(desc).contains("General Agent"),
                    "setting {} description leaked General Agent in zh-CN",
                    def.key
                );
            }
        }
    }
}
