//! What a model may call a thing or a deed when it looks for a tool. The
//! tools are named and described in English; the search finds them by the
//! author's words too.

/// Other words, and the word of the tools' names they stand for.
const WORDS: &[(&str, &[&str])] = &[
    // deeds
    (
        "create",
        &[
            "add", "new", "make", "insert", "新建", "创建", "新增", "添加", "建立", "加", "建",
            "創建",
        ],
    ),
    ("add", &["create", "new", "新增", "添加", "加"]),
    (
        "put",
        &[
            "create", "add", "new", "edit", "写", "寫", "填", "新建", "添加",
        ],
    ),
    (
        "read",
        &[
            "get", "show", "view", "open", "读", "讀", "看", "查看", "取",
        ],
    ),
    (
        "get",
        &[
            "read", "show", "view", "open", "读", "讀", "看", "查看", "取",
        ],
    ),
    (
        "list",
        &["show", "all", "列", "清单", "清單", "有哪些", "全部"],
    ),
    ("search", &["find", "lookup", "query", "搜", "找", "查"]),
    (
        "update",
        &[
            "edit", "change", "modify", "set", "改", "修改", "编辑", "編輯", "更新",
        ],
    ),
    (
        "set",
        &["edit", "change", "update", "write", "改", "设", "設", "填"],
    ),
    (
        "replace",
        &[
            "edit", "change", "rewrite", "modify", "update", "write", "改", "替换", "替換", "重写",
            "润色", "写", "寫",
        ],
    ),
    ("rename", &["改名", "重命名"]),
    ("move", &["reorder", "移", "挪", "排序"]),
    ("trash", &["delete", "remove", "删", "刪", "去掉"]),
    ("delete", &["remove", "trash", "删", "刪"]),
    ("remove", &["delete", "删", "刪", "去掉", "移除"]),
    (
        "restore",
        &[
            "recover", "revert", "undo", "恢复", "恢復", "还原", "還原", "撤销",
        ],
    ),
    // things
    (
        "entry",
        &[
            "chapter",
            "character",
            "person",
            "people",
            "place",
            "note",
            "item",
            "条目",
            "條目",
            "章",
            "人物",
            "角色",
            "地点",
            "地點",
            "故事线",
            "故事線",
            "大纲",
            "大綱",
        ],
    ),
    (
        "prose",
        &[
            "text",
            "body",
            "paragraph",
            "content",
            "chapter",
            "正文",
            "段落",
            "文字",
            "章节",
            "章節",
        ],
    ),
    (
        "comment",
        &[
            "annotation",
            "review",
            "todo",
            "note",
            "批注",
            "批註",
            "待办",
            "待辦",
            "审阅",
        ],
    ),
    ("relation", &["relationship", "link", "关系", "關係"]),
    ("template", &["模板", "范本", "範本"]),
    (
        "module",
        &[
            "field",
            "fields",
            "property",
            "plot",
            "grid",
            "table",
            "模块",
            "模塊",
            "字段",
            "欄位",
            "情节表",
            "情节规划",
            "摘要",
        ],
    ),
    (
        "timeline",
        &[
            "lane",
            "track",
            "pin",
            "时间线",
            "時間線",
            "泳道",
            "视图",
            "視圖",
            "刻度",
        ],
    ),
    (
        "asset",
        &[
            "image", "picture", "photo", "file", "pdf", "素材", "图片", "圖片", "文件",
        ],
    ),
    ("folder", &["素材夹", "素材夾"]),
    (
        "snapshot",
        &["history", "version", "历史", "歷史", "快照", "版本"],
    ),
    (
        "history",
        &["snapshot", "version", "历史", "歷史", "快照", "版本"],
    ),
    ("memory", &["remember", "记忆", "記憶", "记住", "記住"]),
    ("fact", &["设定", "設定", "事实", "事實"]),
    (
        "membership",
        &["hang", "attach", "归属", "歸屬", "挂", "掛"],
    ),
    ("project", &["book", "项目", "項目", "书名", "全书"]),
    ("book", &["project", "书", "書", "字数", "字數"]),
    ("tab", &["标签", "標籤", "左栏"]),
    ("skill", &["技能"]),
];

/// Words that say nothing about which tool is meant.
const EMPTY: &[&str] = &[
    "a", "an", "and", "by", "for", "from", "in", "into", "it", "of", "on", "or", "the", "to",
    "tool", "tools", "with",
];

/// One word of a query, and the words of the tools it may stand for.
pub(crate) struct Term<'a> {
    said: &'a str,
    means: Vec<&'static str>,
}

pub(crate) fn terms(query: &str) -> Vec<Term<'_>> {
    let said: Vec<&str> = query
        .split(|c: char| c.is_whitespace() || ",;，。、；".contains(c))
        .filter(|word| !word.is_empty())
        .collect();
    let empty = |word: &&str| EMPTY.contains(word);
    let all_empty = said.iter().all(empty);
    said.into_iter()
        .filter(|word| all_empty || !empty(word))
        .map(|said| Term {
            said,
            means: WORDS
                .iter()
                .filter(|(_, others)| {
                    others.iter().any(|other| {
                        // Chinese runs on: 「新建条目」 is two words.
                        said == *other || (!other.is_ascii() && said.contains(other))
                    })
                })
                .map(|(word, _)| *word)
                .collect(),
        })
        .collect()
}

/// How well a tool answers `terms`: a word of its name counts more than one
/// of its description, and a word said more than one it may stand for.
pub(crate) fn score(terms: &[Term<'_>], name: &str, about: &str) -> u32 {
    let segments: Vec<&str> = name.split(['.', '_']).collect();
    terms
        .iter()
        .map(|term| {
            let said = if name == term.said || segments.contains(&term.said) {
                5
            } else if name.contains(term.said) {
                4
            } else if about.contains(term.said) && term.said.is_ascii() {
                2
            } else if about.contains(term.said) {
                // A run of Chinese found whole, a level's 「新建章节」, says
                // no less than the words in it may stand for.
                3 * term.means.len().max(1) as u32
            } else {
                0
            };
            let meant = |word: &&&str| segments.contains(*word);
            // Each thing a run of Chinese names counts on its own.
            let means = if term.said.is_ascii() {
                3 * u32::from(term.means.iter().any(|word| segments.contains(word)))
            } else {
                3 * term.means.iter().filter(meant).count() as u32
            };
            said.max(means)
        })
        .sum()
}
