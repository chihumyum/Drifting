//! The active contracts of the canonical model, and the tests that hold
//! each one.
//!
//! Authored data lives in Loro documents that merge on their own, so a rule
//! cannot be "rejected at write time" across devices: two devices can each
//! make a valid change whose merge breaks it. Every rule therefore names how
//! it holds:
//!
//! - [`Mechanism::Command`]: the command layer (F3) refuses the write locally;
//! - [`Mechanism::Read`]: readers tolerate the broken state (a relation whose
//!   end is gone is not shown);
//! - [`Mechanism::Repair`]: a deterministic background repair writes the fix
//!   (the same fix on every device, so repairs converge);
//! - [`Mechanism::Structure`]: the data structure makes the broken state
//!   impossible (Loro's tree has no cycles; a field list has its own slot).
//!
//! [`INVARIANTS`] is the list; [`DIVERGENCES`] records the operations the
//! 0.1 interface and the 0.1 Agent tools did differently, each with the
//! single meaning the canonical command implements. Both are checked: this
//! crate's tests assert the list's shape (every rule tested or listed in
//! [`NOT_YET_TESTED`]), and `dr-doc`'s `every_named_test_exists` fails when
//! a test named here is no longer in a crate of the workspace. Deleting a
//! test that holds a contract therefore needs the contract changed here too.
//!
//! Only contracts in force are listed. The fixed-domain rules retired at the
//! canonical v3 cutover are named in `docs/rust-rewrite/v3-cutover.md`. The
//! audit of the 0.1 client this list started from (where the old client
//! enforced each rule, and the old rules deliberately not carried over) was
//! removed with the cutover clean-up of 2026-11-12 and is in the history of
//! this file.

use serde::Serialize;

/// How an invariant holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mechanism {
    /// The command layer prevents it (F3; `dr-model` has the predicate).
    Command,
    /// Readers tolerate a merge that breaks it.
    Read,
    /// A deterministic background repair restores it.
    Repair,
    /// The structure makes it impossible.
    Structure,
}

/// One invariant.
#[derive(Clone, Debug, Serialize)]
pub struct Invariant {
    /// Stable short id, e.g. `REL-ENDPOINTS`.
    pub id: &'static str,
    /// The rule, in plain Chinese.
    pub rule: &'static str,
    pub holds_by: &'static [Mechanism],
    /// How exactly, and where in the code.
    pub how: &'static str,
    /// Tests that exercise the mechanism, in any crate of the workspace
    /// (the list's own rules live in `dr-model` / `dr-doc`, commands in
    /// `dr-workspace`, storage in `dr-store`, pages in the `dr-view-*` crates).
    pub tests: &'static [&'static str],
}

/// Where the 0.1 interface and the 0.1 Agent tools did the same operation
/// differently. The canonical model runs both through one command (F3); each
/// entry records the meaning chosen, its status and the command's tests.
#[derive(Clone, Debug, Serialize)]
pub struct Divergence {
    pub id: &'static str,
    /// The operation, in plain Chinese.
    pub topic: &'static str,
    /// What the old interface did.
    pub ui: &'static str,
    /// What the old Agent tools did.
    pub agent: &'static str,
    /// Where the 0.1 client did it (`path:lines` under the repository root,
    /// as of the audit of 2026-11-07).
    pub legacy: &'static [&'static str],
    /// The proposed single meaning for interface and Agent alike.
    pub proposal: &'static str,
    /// Where it stands now.
    pub status: &'static str,
    /// Tests of the unified command (in `dr-workspace`).
    pub tests: &'static [&'static str],
}

use Mechanism::*;

macro_rules! inv {
    ($id:literal, $rule:literal, [$($m:ident),*], $how:literal, [$($t:literal),*]) => {
        Invariant { id: $id, rule: $rule, holds_by: &[$($m),*], how: $how, tests: &[$($t),*] }
    };
}

pub const INVARIANTS: &[Invariant] = &[
    inv!(
        "ID-FORMAT",
        "实体 id 是非空、无控制字符的字符串；新 id 是 uuidv7；平局时按 UTF-8 字节比较",
        [Structure],
        "dr_model::id 的 id 类型只能经 parse 构造；Ord 即字节序",
        [
            "ids_reject_garbage",
            "ids_order_bytewise_like_the_old_client",
            "new_ids_are_uuid_v7_and_increase"
        ]
    ),
    inv!(
        "UNKNOWN-KEPT",
        "不认识的字段、取值、标记原样保留，不丢、不改写",
        [Structure, Read],
        "枚举都是开放的（Other 原样读写）；书目写入逐字段，不重写整个实体；未配置的标记键按 None 扩展；对话条目是不可变的 JSON 字符串，读不懂的整条保留、跳过（CONVERSATION-READ）",
        [
            "unknown_values_survive",
            "unknown_fields_survive_an_edit",
            "conversation_unknown_content_is_preserved_and_invalid_ids_rejected"
        ]
    ),
    inv!(
        "DOC-IDENTITY",
        "一份字节只能当作它自己那篇文档载入",
        [Command],
        "Core::load 先逐份校验 Loro 校验和（坏字节报错，不让解码器照坏长度申请内存），导入后比对 meta.doc / meta.book，再导入创世",
        [
            "loading_bytes_of_another_document_fails",
            "loading_another_books_bytes_fails",
            "corrupted_bytes_are_an_error_not_a_crash"
        ]
    ),
    inv!(
        "PEER-RESERVED",
        "设备对等方不与创世对等方、Loro 保留值冲突",
        [Structure, Command],
        "创世对等方最高位置 1；设备和导入对等方最高位为 0；load/set_peer 拒绝保留值",
        [
            "peer_kinds_do_not_overlap",
            "loading_bytes_of_another_document_fails"
        ]
    ),
    inv!(
        "ONE-ORIGIN-PER-COMMIT",
        "一次提交只有一个来源；作者撤销只撤作者自己的输入",
        [Structure],
        "每篇文档一个写入者（edit 要 &mut）；transact 先设好下次提交的来源，隐式提交也带同一来源；撤销排除 user 以外的来源前缀，作者的命令 user:command 也排除（由工作区的日志撤）",
        [
            "author_undo_never_removes_agent_or_sync_text",
            "the_editors_undo_leaves_the_authors_commands_out",
            "resolving_a_deleted_anchor_inside_an_agent_write_keeps_its_origin",
            "a_failed_edit_still_commits_what_it_applied",
            "only_user_writes_are_author_undoable",
            "every_commit_is_durable_when_the_command_returns",
            "the_editor_layer_undoes_only_the_authors_typing"
        ]
    ),
    inv!(
        "AGENT-MESSAGE",
        "Agent、导入的历史来源可识别；存量 mirror 来源编码仍可读取",
        [Structure],
        "这三种提交带提交信息 agent:<会话>/<轮>、mirror、import（Origin::commit_message），存进 Loro 历史、随快照和同步走、压缩删不掉；作者自己的提交不带",
        [
            "agent_commits_carry_a_durable_message",
            "import_and_mirror_commits_carry_their_origin_as_message",
            "origins_round_trip"
        ]
    ),
    inv!(
        "COMMIT-PERSISTED",
        "每一次本机写入都交给存储，存储里的字节能还原出同一篇文档",
        [Structure],
        "edit / undo / repair 都返回 Committed（恰好这次提交的更新字节）",
        [
            "commits_replay_into_the_same_document",
            "undo_of_a_merge_restores_both_ids"
        ]
    ),
    inv!(
        "SEED-REQUIRED",
        "创建条目、模块、关系和共享记录时，先校验所需字段和目标",
        [Command, Read],
        "canonical F3 先验证模板、住处、模块和端点，失败前不写；原始数据中的未知字段继续保留",
        [
            "v3_structure_validation_happens_before_writes",
            "random_commands_keep_the_invariants"
        ]
    ),
    inv!(
        "IMMUTABLE-AFTER-CREATE",
        "模块补丁归属不串到另一条目，写作日的设备和日期创建后不变",
        [Command, Structure],
        "补丁命令显式验证 entry＋module 的所属；写作日：设备和日期就是键",
        ["writing_day_keys"]
    ),
    inv!(
        "JSON-FIELDS",
        "不透明 JSON 原值整体保存；模板正文使用独立的书内模块文档",
        [Command, Read],
        "不透明 provenance／批注 metadata 保留为整值；结构化模板与模块逐字段更新，正文在书内 template 文档，不再读取旧 App fallback",
        [
            "json_fields_are_kept_whole",
            "v3_template_prose_is_book_scoped_and_copied_once"
        ]
    ),
    inv!(
        "NAME-NONEMPTY",
        "名字和标题去掉首尾空白后不能为空",
        [Command, Read],
        "dr_model::check::non_empty_name；读取时空名由界面显示占位",
        [
            "shared_payload_and_size_checks",
            "books_create_list_update_trash",
            "unknown_commands_and_bad_input"
        ]
    ),
    inv!(
        "BOOK-TRASH",
        "书进废纸篓记在 meta.deleted_at，30 天后彻底删除",
        [Command],
        "F3 的删除命令写 deleted_at；到期清理由存储（F2）做：删掉这本书的全部文档",
        ["books_create_list_update_trash"]
    ),
    inv!(
        "BOOK-PURGE",
        "彻底删书时，属于它的一切都删掉",
        [Structure, Command],
        "一本书就是它的书目文档加正文文档（模板文档也在里面）；F3 的 book.purge 只删「最近删除」里的书：关掉它打开的文档，按存储（F2）登记的这本书的文档逐篇删、书目文档最后删，再删它的资源和日志行，不能撤销；存储记下删过的文档，同步再送来的副本不收，不需要外键级联",
        [
            "purging_a_book_deletes_it_for_good",
            "a_purged_book_does_not_come_back_with_sync"
        ]
    ),
    inv!(
        "TRASH-AND-PURGE",
        "进废纸篓是写 deleted_at，恢复是清掉；彻底删除是删键，id 永不重用",
        [Structure],
        "书目写入：deleted_at 字段 / purge 删键；读取时废纸篓里的不进章节、关系等列表",
        [
            "chapters_sort_by_order_then_id_and_ideas_ignore_book_order",
            "trash_hides_only_the_trashed_members_and_restore_brings_the_rows_back"
        ]
    ),
    inv!(
        "NODE-HAS-PROSE",
        "每个实际正文模块的空正文都有确定创世，不回到旧节点类型",
        [Structure],
        "确定性的创世：还没有字节的正文文档就是创世那一份空段落，所有设备一样",
        ["genesis_is_deterministic_and_concurrent_init_merges"]
    ),
    inv!(
        "REL-KINDS",
        "关系只连活条目",
        [Command, Read],
        "命令接收条目 id；读取时只显示活条目",
        ["a_relation_pair_requires_distinct_live_entries_and_a_live_relation"]
    ),
    inv!(
        "REL-ROW-SIDES",
        "关系行的两侧互斥且都至少有一个活条目；合并留下的空边、指着别的设备已清除的条目的成员读作不在，这样的行不算「最后一行」，下一次关系写入顺手清掉",
        [Structure, Command, Read],
        "逐条目合并的 members 映射；回收时只隐藏成员，清除时从行中移除。合并以后：dr_model::v3::kept_relation_rows 去掉已不存在的条目、丢掉有一边空了的行（写入按它规划、按它数行），visible_relation_rows 再去掉最近删除里的成员；每条关系写入在同一次提交里先调 BookTxnV3::prune_relation_rows 清掉这两样（不进撤销）。只剩最近删除里的条目的一边照旧算一行，数据留着",
        [
            "a_row_keeps_two_disjoint_entry_sides_and_does_not_duplicate_pairs",
            "a_concurrent_member_lands_on_only_one_side",
            "trash_hides_only_the_trashed_members_and_restore_brings_the_rows_back",
            "purge_prunes_members_and_empty_rows_without_purging_the_relation",
            "same_named_relations_read_as_the_earliest",
            "a_row_two_removals_emptied_does_not_count_and_is_cleaned",
            "a_member_purged_on_the_other_device_reads_gone_and_is_cleaned",
            "a_row_whose_side_is_all_in_recently_deleted_keeps_counting",
            "the_rest_of_the_book_reads_what_the_rules_say"
        ]
    ),
    inv!(
        "REL-ROW-CONVERGENCE",
        "两台设备向同一行同一侧加不同条目时都保留",
        [Structure],
        "每个条目有独立的 Loro map key",
        ["concurrent_adds_to_the_same_relation_side_both_survive"]
    ),
    inv!(
        "REL-TYPE-EXISTS",
        "关系行属于存在的关系",
        [Command, Read],
        "关系删除时同次删除行；删掉最后一行（只数算数的行）时同次删掉关系，一步撤销；撤销建一对时，同一步建的关系只在没有别人的行时一起去掉；只读存在关系的行",
        [
            "deleting_the_last_row_and_its_linked_description_undoes_in_one_step",
            "a_relation_row_without_its_definition_does_not_project",
            "undoing_a_pair_with_a_new_relation_keeps_the_relation_others_put_rows_in"
        ]
    ),
    inv!(
        "REL-SEMANTIC-UNIQUE",
        "同一关系的同一对只算一次；两台设备同时给同一对开了行，合并以后两行都列着、这一对算一次，删掉它两行里都没了",
        [Command, Read],
        "命令用已有行或拒绝重复；双向读对时按无向对去重，保留两侧的原值。合并出来的重复同样处理：列表保留各行，计数和图按 dr_model::v3::pair_key 算一对；移出条目、删行时 plan_pair_removal 把同样的对从这种关系的别的行里一起拿掉，撤销放回每一行（只拿掉所有对都在里面的成员；两边都还和别的条目成对、单独拿不掉这一对的行留着它）",
        [
            "writing_an_existing_pair_returns_the_row_without_a_write",
            "direction_switch_keeps_both_sides_and_projects_reciprocal_pairs_once",
            "shown_rows_keep_repeated_pairs_and_drop_a_side_left_in_the_trash",
            "a_pair_leaves_every_row_that_holds_it_alone",
            "the_same_pair_in_two_rows_reads_once_and_leaves_both_rows_together"
        ]
    ),
    inv!(
        "RT-DIRECTION",
        "一种关系全卡同一个方向，切换时左右不变",
        [Structure, Command],
        "方向只存定义",
        ["direction_switch_keeps_both_sides_and_projects_reciprocal_pairs_once"]
    ),
    inv!(
        "RT-NAME",
        "规范名 = 去首尾空白 + ASCII 小写，每本书里不重复；两台设备各建或改成同一个名字，合并以后读作一种：最早建的那一种",
        [Structure, Command, Read],
        "RelationTypeWriterV3::name 同时写规范名，修改前拒绝重名（比所有存着的定义）。读取：dr_model::v3::relation_type_winners 按 (created_at, id) 取最早的那一种显示，别的那几种的行读作它的行（BookViewV3::relation_types 只给它，relations 把行指到它）；命令把哪一个 id 都当它，改名同次改这一组的每个定义（仍读作一种），删除同次删这一组的定义和行；帮手按名字找只找显示的那一种，不报歧义",
        [
            "duplicate_normalized_relation_name_is_refused_on_rename",
            "same_named_relations_read_as_the_earliest",
            "two_relations_with_one_name_read_as_the_earliest_and_move_together",
            "the_agent_finds_one_relation_by_a_name_two_devices_gave_two"
        ]
    ),
    inv!(
        "REL-GENESIS-EMPTY",
        "新书没有内置关系，新写书项目没有关联模块",
        [Structure],
        "书目创世和写书项目模板均不建关系",
        [
            "book_genesis_sets_version_5_and_starts_without_relations",
            "novel_project_template_populates_stable_templates_roots_and_categories"
        ]
    ),
    inv!(
        "ENTRY-TEXT-LINK-RANGES",
        "批注和关系描述里的链接按字符区间记录活条目",
        [Structure, Command, Read],
        "使用 LoroText 合并编辑；读时按活条目解析名称，失效链接保留原字",
        [
            "linked_text_round_trips_resolves_renames_and_suppresses_trashed_targets",
            "concurrent_disjoint_linked_text_edits_keep_both_additions_and_the_entry_mark",
            "link_planning_respects_aliases_ownership_explicit_links_and_the_setting",
            "later_names_do_not_backfill_existing_comments_or_descriptions",
            "checklist_and_marker_comments_copy_entry_links_from_the_prose",
            "book_text_links_do_not_add_prose_cooccurrences"
        ]
    ),
    inv!(
        "CMT-TARGET",
        "批注的目标要么全空（浮动），要么种类和 id 都有，且是可批注的种类（条目或素材库里的文件）",
        [Command, Read],
        "EntityKind::may_be_commented_v3；直接挂在素材库文件上的批注不带模块、可带图或 PDF 页的区域；读取时目标不在或在最近删除里就标 target_missing，显示为「未定位」，不丢",
        [
            "comments_keep_unlocated_targets_and_anchor_into_prose",
            "v3_comments_address_modules_validate_anchors_and_restore_after_reopen",
            "comments_with_anchors_and_metadata",
            "asset_direct_region_comments_survive_reopen",
            "the_rest_of_the_book_reads_what_the_rules_say"
        ]
    ),
    inv!(
        "CMT-ENUMS",
        "批注的状态、作者种类、写入渠道、来源（origin）取值固定；批注没有优先级（格式 5，2026-11-15 去掉）",
        [Read],
        "开放枚举；旧值（如 copilot）照读；导入 0.1 时优先级不带过来，回执记 comment-priority-dropped",
        [
            "unknown_values_survive",
            "comments_keep_unlocated_targets_and_anchor_into_prose",
            "comments_with_anchors_and_metadata",
            "asset_import_keeps_comments_and_file_links_and_reports_retired_relation_ends"
        ]
    ),
    inv!(
        "MEMORY-ENUMS",
        "Project Memory 的种类、来源、状态取值固定",
        [Read],
        "开放枚举",
        ["unknown_values_survive"]
    ),
    inv!(
        "AST-IMMUTABLE",
        "资源的二进制身份（种类、MIME、大小、sha256、尺寸）写一次就不变",
        [Command],
        "BookTxnV3::put_asset：同一 id 不同二进制身份拒绝；asset.rename / asset.trash / asset.restore 只改名字或删除时间，不改二进制身份",
        [
            "assets_and_media_modules",
            "asset_library_keeps_unreferenced_and_tracks_usages_trash_restore_purge"
        ]
    ),
    inv!(
        "ASSET-LIBRARY-KEEPS-UNREFERENCED",
        "素材库里的文件不因为没人引用而被清掉；只有从素材库删掉、又从最近删除清掉的文件才删字节",
        [Structure, Command, Read],
        "assets 就是素材库的清单；删除只写 deleted_at（进最近删除，用到它的媒体模块、正文嵌入、批注读作占位或隐藏），asset.restore 清掉 deleted_at 后恢复，只有 asset.purge 删键、清本机资源字节并留一条删除记录（purged_asset，随同步走），collect_asset_garbage 只清未完成导入的临时目录",
        ["asset_library_keeps_unreferenced_and_tracks_usages_trash_restore_purge"]
    ),
    inv!(
        "AST-SHAPE",
        "资源：大小为正，sha256 是 64 位小写十六进制，图片有尺寸，PDF 没有",
        [Command],
        "dr_model::check::asset_shape",
        [
            "shared_payload_and_size_checks",
            "sha256_shape",
            "assets_and_media_modules"
        ]
    ),
    inv!(
        "ASSET-BYTES",
        "资源字节到了才能显示",
        [Read],
        "元数据（书目文档的 assets）和字节（存储的本机资源目录，F2）分开；界面读不到字节时在画面上说一句没有这个文件（M19 的 Trouble::Missing），不报错、不崩。字节同步到达后自动重新显示要等 F2 的资源同步，现在是打开页面时读一次",
        ["a_material_without_its_file_says_so"]
    ),
    inv!(
        "FILE-REFS-LIVE",
        "链接、嵌入、媒体模块、批注指向的文件都在，没进最近删除",
        [Read],
        "读取时不在：正文链接读作普通文字的样子（prose.shape 的 missing_links），嵌入和媒体模块显示占位（missing_embeds、missing），直接挂在文件上的批注标成找不到原处；数据留着，恢复后回来（kernel-v5.md 第 11、19 节）",
        [
            "a_prose_link_to_a_file_is_a_usage_and_reads_as_text_while_the_file_is_trashed",
            "a_trashed_file_unlocates_its_comments_until_restored",
            "asset_library_keeps_unreferenced_and_tracks_usages_trash_restore_purge"
        ]
    ),
    inv!(
        "MEDIA-ASSET-ONCE",
        "同一个文件在同一个媒体模块里只出现一次",
        [Command],
        "check::check_media_asset_once（module.put_media）：第二项放同一个文件拒绝，改这一项自己不拒；批注的「哪一处」因此用文件指媒体模块里的那一项",
        ["a_file_goes_into_a_media_module_once"]
    ),
    inv!(
        "ASSET-BYTES-UNIQUE",
        "素材库里同样的字节只有一个文件",
        [Command],
        "asset.put：同样的 sha256、大小和种类已有一个文件时给回它的 id（在最近删除里就恢复），调用方为新 id 存的那份字节删掉；导入 0.1 时字节相同的两个文件并成一个",
        [
            "the_same_bytes_put_again_give_back_the_file_already_there",
            "materials_that_do_not_come_over_are_each_one_line_of_the_report"
        ]
    ),
    inv!(
        "ASSET-FOLDER-TREE",
        "素材夹套成一棵树：上一级是素材夹或最外层，不成环",
        [Command, Read],
        "v3::check_asset_folder_parent（asset_folder.move）拒绝挪到自己或自己下面；读取时合并出的环不算进了最近删除（往上找到环就停）",
        ["asset_folders_nest_rename_move_and_keep_their_order_across_reopen"]
    ),
    inv!(
        "ASSET-FOLDER-TRASH",
        "素材夹进最近删除时，里面的文件和素材夹一起进，恢复时一起回来；清除时一起清除、删字节",
        [Command],
        "asset_folder.trash 在同一次提交里给里面还活着的文件和素材夹写删除时间和 trashed_with（带走它们的那个素材夹），一步撤销；asset_folder.restore 只带回 trashed_with 是同一批的，自己先进了最近删除的留着；asset_folder.purge 清除整棵、删本书的字节",
        [
            "trashing_a_folder_takes_its_files_and_folders_and_comes_back_both_ways",
            "purging_a_folder_deletes_the_bytes_of_its_files"
        ]
    ),
    inv!(
        "TASK-COMMENT-ONE",
        "每个清单项有且只有一条批注，勾和批注的状态一致",
        [Command, Structure],
        "comment.project 从正文本身读清单项的字和勾：那一行在批注就在，改了字跟着改，删了跟着删（解没解决都删）；comment.update 对清单来的批注解决、重开写的是正文里那一项的勾，一步撤销；id 由（种类、文档、块）算出，两台设备同一条；导入 0.1 时状态和勾不一致以勾为准",
        [
            "checklist_items_are_comments_whose_tick_is_their_status_both_ways",
            "a_checklist_item_is_one_comment_on_every_device_and_a_late_tick_waits",
            "a_checklist_todo_whose_state_disagrees_with_its_tick_imports_as_the_tick"
        ]
    ),
    inv!(
        "KV-LIST",
        "字段列表各有归属（项目设定、故事线模板、故事线字段、分类模板字段、要素字段），按位置键排、平局按 id；键和值都空的条目不要",
        [Structure, Read],
        "每种列表是自己实体上的一个 mergeable 映射，条目 id 为键；读取时跳过全空条目",
        ["key_value_lists_merge_by_entry_and_skip_empties"]
    ),
    inv!(
        "PLOT-GRID",
        "每个情节规划模块独立持有行列和格子；尺寸有界，格子引用存在的行列",
        [Structure, Command, Read],
        "按条目和模块存一张（键 <条目>/<模块>）；新表的三行三列是种子变更、id 确定（PlotRowId / PlotColId::default_for_entry），两台设备同时新建也只有 3 × 3，晚到的默认值盖不掉作者的改动；check::plot_cell_size；读取时尺寸夹到范围内，行或列不在的格子不显示",
        [
            "plot_grids_skip_orphan_cells_and_clamp_sizes",
            "a_grid_created_on_two_devices_is_three_by_three_and_keeps_its_labels",
            "seeds_merge_into_one_and_never_beat_a_real_edit",
            "shared_payload_and_size_checks"
        ]
    ),
    inv!(
        "WRITING-DAY",
        "写作日是（设备，日期）一条，日期 YYYY-MM-DD，字数不为负；一天的字数是各设备之和",
        [Structure, Command, Read],
        "键就是 设备|日期，存在这本书的 stats:<书>（kernel-v4.md §8；0.1 源格式的书目文档里另有一份，只在导入时读）；写入时负数记成 0；读取时坏键、负数跳过",
        [
            "writing_day_keys",
            "days_validate",
            "writing_days_sum_over_devices",
            "two_devices_create_one_stats_document_and_keep_each_others_days"
        ]
    ),
    inv!(
        "BODY-ENDS-WITH-NEWLINE",
        "正文永远以创世写的那个换行结尾",
        [Structure],
        "插入只在最后一个字符之前；删除不删最后一个字符；回车在光标处插换行；撤销删不到创世字符",
        [
            "the_final_newline_cannot_be_removed",
            "three_peers_converge"
        ]
    ),
    inv!(
        "BLOCK-ID-UNIQUE",
        "每段有块 ID，全文唯一，跟着文字走",
        [Structure, Read, Repair],
        "新块 ID 用自己那个换行的操作 ID；读取时重复的第一个保留；导入后确定性修复",
        [
            "enter_keeps_block_ids_with_the_text",
            "concurrent_enter_at_one_end_converges_with_unique_ids",
            "readers_hide_later_duplicates_until_repair",
            "repair_is_deterministic",
            "three_peers_converge"
        ]
    ),
    inv!(
        "BLOCK-ATTRS-ON-NEWLINE",
        "段落属性只在段尾换行上，行内标记不在换行上",
        [Structure, Read],
        "新写的换行把段落属性写全、行内标记清掉；读取时只认换行上的段落属性，忽略换行上的行内标记",
        [
            "block_attrs_round_trip_and_stay_on_the_newline",
            "inline_styles_skip_newlines_and_respect_the_profile",
            "entity_links_overlap_and_do_not_expand"
        ]
    ),
    inv!(
        "BLOCK-ATTR-RANGES",
        "标题只有 H1/H2/H3，缩进 0–8",
        [Structure, Read],
        "类型化的 Heading 与 BlockAttrs；读取时越界的标题读成正文段落、缩进夹到 0–8",
        [
            "heading_levels",
            "block_attrs_round_trip_and_stay_on_the_newline"
        ]
    ),
    inv!(
        "PROFILE",
        "所有正文文档共用同一种正文格式档，列表、任务、代码块、提示块、高亮、行内代码与表格对全部正文开放",
        [Command, Read],
        "ProseProfile 仅保留 Prose，ProseTxn 与读取路径对所有正文文档同等放行全部段落属性、行内标记与表格嵌入；非正文文档 profile() 为 None",
        [
            "inline_styles_skip_newlines_and_respect_the_profile",
            "inheritance_follows_the_schema"
        ]
    ),
    inv!(
        "ENTITY-LINK",
        "人物链接在前后打字不扩展、中间打字算进去；不同目标可重叠；不跨段",
        [Structure, Read],
        "每个目标一个键 entity:<id>，ExpandType None；按段切开打；读取时换行处断开",
        ["entity_links_overlap_and_do_not_expand"]
    ),
    inv!(
        "EMBED-ENTRY",
        "嵌入占位指向 embeds 里的条目；没有占位指向的条目留着，后台清理",
        [Read, Repair],
        "embed_refs / embed / orphan_embeds；ProseTxn::drop_orphan_embeds",
        ["embeds_are_placeholders_with_side_entries"]
    ),
    inv!(
        "ANCHOR",
        "锚点不丢：各设备解析到同一范围；锚住的字全删后收成一个点，批注还在",
        [Structure, Read],
        "一对 Loro 光标；替换光标存 AnchorCache，不回写书目文档；解析前确认两个光标都指向这篇正文，坏锚点读成「未定位」",
        [
            "anchors_exclude_edge_typing_and_collapse_on_delete",
            "anchors_survive_merge_and_encoding",
            "anchor_cache_keeps_the_replacement_locally",
            "anchors_into_another_container_read_as_unlocated",
            "untouched_anchor_keeps_its_text",
            "three_peers_converge"
        ]
    ),
    inv!(
        "PROSE-OWNER",
        "正文文档要有书目里的实体",
        [Read, Repair],
        "BookViewV3::owns_prose；没有主人的正文文档读取时忽略，由 F2 清理（彻底删除和另一台设备的编辑并发时会出现）",
        ["timeline_view_requires_lane_membership_and_prose_ownership_works"]
    ),
    inv!(
        "ORDER-POS",
        "纯列表（补丁、媒体模块里的文件、键值列表、情节规划的行列、表格的行列、左栏 Tab）的顺序是分数索引位置键，不是数字；平局按 id",
        [Structure, Read],
        "dr_model::pos（照搬 Rocicorp fractional-indexing 4.0.0，旧键逐字节保留）；挪一项只改这一项的键，两台设备各自重排再合并也不会互相打乱；条目树的兄弟顺序由 LoroTree 自己的分数索引管；读取时缺键或坏键排到最后",
        [
            "matches_the_js_library",
            "many_keys_are_ordered_and_between",
            "concurrent_reordering_keeps_both_intents"
        ]
    ),
    inv!(
        "TODO-SINGLE-TRUTH",
        "待办只有一份真相：链了待办的任务行没有自己的勾选状态，显示待办的状态",
        [Structure, Read],
        "BlockAttrs 里 todo 有值时 checked 不写、读时忽略；界面读 BookView::todo_done。格式 5 不再写这种链接（导入 0.1 时去掉，记 task-todo-link-replaced-by-projection）：清单项的勾就是它的状态，批注跟着勾（TASK-COMMENT-ONE）",
        [
            "a_task_line_linked_to_a_todo_has_no_state_of_its_own",
            "projected_todos_are_one_entity_on_every_device"
        ]
    ),
    inv!(
        "PROJECTED-TODO-ID",
        "从正文生成的批注（TODO: 标记、正文清单项）在每台设备上是同一个实体",
        [Structure],
        "id 由（种类、文档 id、块 ID）算出：CommentId::for_projection；来源种类和块是正式字段 projection / projection_block；两台设备各自生成也只有一个，不需要去重。投出的内容（origin、目标、状态、任务文字 body）是种子变更（BookTxnV3::project_todo）：两边投同一个标记只有一份正文，晚到的投影不会把已解决的重新打开",
        [
            "projected_todos_are_one_entity_on_every_device",
            "derived_ids",
            "a_marker_projected_on_two_devices_is_one_todo_with_one_body",
            "a_late_projection_never_reopens_a_resolved_todo",
            "a_todo_projected_again_after_its_marker_came_back_starts_fresh",
            "seeds_merge_into_one_and_never_beat_a_real_edit"
        ]
    ),
    inv!(
        "NO-HOT-FIELDS",
        "书目文档里不放随打字高频变化的字段",
        [Structure],
        "节点没有 updated_at（旧版每次正文投影都刷新它）；「最近编辑」从本机索引（F2）取；写作日和快照点清单不在书目文档里，在 stats:<书>、checkpoints:<书>",
        [
            "writing_days_sum_over_devices",
            "writing_days_and_checkpoints_leave_the_book_document_alone"
        ]
    ),
    inv!(
        "ENTITY-RESTORE",
        "从历史快照恢复一个对象时，连同它当时的标题、梗概、字段等元数据一起恢复，书里别的东西不动",
        [Command],
        "完整条目快照包含原始条目、关联记录与全部正文；restore 先预检版本、身份和无损可表示性，再用 SQLite 多文档原子提交；失败与并发均不覆盖新输入",
        [
            "restoring_an_entity_writes_its_old_fields_back",
            "complete_restore_and_pre_restore_checkpoint_survive_reopen_and_preserve_other_entries",
            "stale_book_or_body_refuses_every_write_and_preserves_new_input"
        ]
    ),
    inv!(
        "STYLE-TABLE-ONE-SOURCE",
        "所有配置 Drifting 文档的地方用同一张样式表（每个标记键的扩展规则）",
        [Structure, Command],
        "唯一来源是 dr_doc::schema::STYLE_TABLE 加 DEFAULT_EXPAND，dr_doc::schema::configure 照它配置；Loro 在打标记时把规则写进标记本身、之后各设备都照它走，所以一张错表写出来的是错数据。别处（gpui-prose）要么调 configure，要么用一模一样的表，dr-editor 用 style_table_mismatches 对拍",
        [
            "the_style_table_covers_every_mark_key_once",
            "mismatches_name_every_difference",
            "a_mark_made_under_another_table_keeps_its_rule"
        ]
    ),
    inv!(
        "CROSS-DOC-ORDER",
        "一个命令同时写正文文档和书目文档时，先写正文、再写书目",
        [Command],
        "F3 的事务顺序；中途失败只留下没有书目实体的正文文档，由 PROSE-OWNER 兜住",
        [
            "v3_invalid_initial_body_leaves_no_documents_and_fault_keeps_no_dangling_entry",
            "a_failure_after_the_prose_leaves_only_an_orphan",
            "prose_written_before_the_book_survives_a_reopen"
        ]
    ),
    inv!(
        "CONVERSATION-APPEND",
        "对话只从已落盘的运行事件追加；一个事件身份只对应一份内容，重放不重复写",
        [Structure, Command],
        "dr-doc 只公开追加（ConversationDoc::append / BorrowedConversation::append），没有删、改、挪的接口；追加前按事件身份查，已有且相同就什么都不写，不同就报错；事件身份、会话、种类守 id 的规则（check_id）。权限请求、运行状态这些本机控制不进对话（M27）",
        [
            "conversation_replay_is_idempotent_and_content_is_immutable",
            "conversation_unknown_content_is_preserved_and_invalid_ids_rejected",
            "honest_devices_converge_and_are_never_refused"
        ]
    ),
    inv!(
        "CONVERSATION-HISTORY",
        "已有的对话条目不删、不改、不挪，对话的身份不变",
        [Command],
        "导入前 conversation::validate_updates 只看这批更新自己的操作：删条目（改和挪也是删加插）、创世以外的人改 meta.v / meta.doc、依赖本机还没有的变更，一律拒；同一份字节在每台设备上得到同一个答案，老实设备之间不会因为各自见过的不同而分叉。F3 的 library_options 把它装进 F2 的导入校验。被拒的更新会挡住同一设备之后的更新，所以同步要按因果顺序送，提前到的等依赖到了再送一次",
        [
            "conversation_import_rejects_deletion_and_reads_a_conflict_alike",
            "a_deletion_is_refused_whatever_the_receiver_has_seen",
            "conversation_import_rejects_reordered_existing_entries",
            "sync_conversation_uses_append_only_document_without_prose_events",
            "honest_devices_converge_and_are_never_refused"
        ]
    ),
    inv!(
        "CONVERSATION-READ",
        "每台设备读出同一份对话；读不懂的条目不挡打开和同步",
        [Read],
        "按列表顺序读，每个事件身份只读第一次出现的那条（内容不同时也读第一条，身份报在 problems().conflicting）；不是字符串、不是 JSON、信封是以后版本的条目跳过并原样保留（problems().unreadable）；读取和载入都不因内容失败；并发追加的先后由 Loro 列表收敛",
        [
            "conversation_concurrent_appends_converge",
            "a_conversation_with_entries_it_cannot_read_still_opens_and_syncs",
            "conversation_import_rejects_deletion_and_reads_a_conflict_alike",
            "honest_devices_converge_and_are_never_refused"
        ]
    ),
    inv!(
        "CONVERSATION-NOT-PROSE",
        "对话文档不是正文：不编辑、不计字数、不搜索、不导出、不投待办，也不会被当成没主人的正文清掉",
        [Structure, Read],
        "DocKind::Conversation 没有 ProseProfile、is_book_text 为假（ProseDoc / BorrowedProse 拒绝打开它）；owns_prose 认它属于书（哪本书由存储记着）；project_todo / projected_todo 只收书的正文",
        [
            "doc_ids_round_trip",
            "conversation_is_not_a_prose_document",
            "conversations_belong_to_the_book_and_project_no_todos",
            "prose_commands_and_editor_reject_conversations_without_writing"
        ]
    ),
    inv!(
        "V3-TREE-NO-CYCLE",
        "树不成环",
        [Structure, Command],
        "entries 是 LoroTree，自身保证移动与合并绝不成环；命令层用 dr_model::v3::check_entry_move 拒绝把条目移到自己或自己的后代下",
        ["v3_entry_tree_never_cycles"]
    ),
    inv!(
        "V3-LEAF-NO-CHILDREN",
        "开关关着的条目下面没有条目；合并后出现时，读取时把这些条目当作住在最近一个开着开关的祖先下面（没有就是根），数据不动，开关再打开就回来",
        [Command, Read],
        "命令层用 dr_model::v3::check_parent_is_level 只接受根或开着开关的活条目做新建、移动、恢复的住处，关开关的命令把住在下面的活条目连同子树一次放进最近删除；读取时 effective_parent_id 跳过开关关着的祖先，底层数据不动",
        ["entries_with_the_switch_off_hold_nothing_and_merge_lifts_to_the_nearest_level"]
    ),
    inv!(
        "V3-ENTRY-TEMPLATE-EXISTS",
        "条目的模板不在了：读取时当作没有模板的条目，只显示已有的数据，不丢",
        [Command, Read],
        "命令层用 dr_model::v3::check_entry_template 检查模板存在且未删除；读取时 Entry::effective_template 在模板缺失或已删时返回 None，visible_fields / visible_kv 照常展示已有数据",
        ["v3_entry_template_exists_or_degrades_to_blank"]
    ),
    inv!(
        "V3-TEMPLATE-SWITCH-KEEPS-DATA",
        "换模板不删数据、不动开关：新模板没有的模块数据原样留着，换回来就回来",
        [Structure, Command, Read],
        "Entry::switch_template 只改 template 字段，开关存在条目上不跟模板走，orphaned_fields 暴露不在当前模板里的原内容；命令层只用 check_entry_template 查新模板存在",
        ["switching_template_keeps_module_data_and_the_switch"]
    ),
    inv!(
        "V3-TEMPLATE-DELETE-UNUSED",
        "只能删没人用的模板；合并后仍有人用已删的模板，照模板缺失容错",
        [Command, Read],
        "命令层用 dr_model::v3::check_template_delete 拒绝删除仍有未删除条目在用的模板；合并冲突下 effective_template 将被删模板的条目当作无模板条目",
        ["v3_template_delete_refuses_when_in_use"]
    ),
    inv!(
        "V3-MEMBERSHIP-RULES",
        "被挂的条目活着、开着「收别处的条目」（只看它自己和它的模板，不沿树继承，不看层级开关）；读取时不满足就忽略这条归属，数据留着",
        [Command, Read],
        "归属只看要挂去的条目，不看成员的模板：check_membership 校验两端活着、宿主 accepts_members 为真；filter_valid_memberships 过滤不满足的归属，Entry::effective_primary 只认仍在有效归属里的宿主",
        ["membership_is_governed_by_the_hosts_switch_and_accept"]
    ),
    inv!(
        "V3-TIMELINE-LANES-FROM-LEVEL",
        "视图绑一个层级（「泳道来自」）：它的泳道是住在这一层里、活着的条目，按左栏里的先后排，上移下移泳道就是改左栏里的先后；开不开「收别处的条目」都是泳道，往上挂卡片（底栏的放卡、换泳道、在泳道上新建）时一起打开（2026-12-04 作者定：视图绑一个层级）。只能绑活着、开着层级的条目；绑着的条目不在了、进了最近删除或关了层级，视图没有泳道，绑定留着；书里旧的泳道清单和幕轨道标记读取时不看，数据留着",
        [Command, Read],
        "TimelineView::level 存绑着的层级；命令层 timeline_view.set_level / timeline_view.put 用 dr_model::v3::check_view_level 校验这次新绑的层级（put 不重查原来就绑着的）；读取时 view_level 不满足就当没绑，is_view_lane / view_lane_ids 按 effective_parent_id 算出泳道，BookViewV3::timeline_view_lanes 与 BookStructureV3::view_lanes 按树里的先后排；timeline_view.place 与 entry.create（带 host）在泳道没开「收别处的条目」时用 membership::turn_accept_on 在同一次提交里打开它，撤销一步收回（换泳道的撤销单 membership.restore 带 accept）；membership.add（左栏）照旧拒绝",
        [
            "v3_timeline_lanes_and_placements_require_lane_membership",
            "a_view_binds_a_level_and_its_lanes_are_what_lives_there_in_left_column_order",
            "an_old_list_of_lanes_and_act_track_mark_are_not_read_and_nothing_is_lost",
            "hanging_the_first_card_on_a_lane_turns_its_switch_on_in_the_same_step",
            "invalid_paths_and_bindings_refuse_without_partial_writes",
            "a_tab_on_a_view_or_a_view_bound_to_something_not_a_level_is_refused"
        ]
    ),
    inv!(
        "V3-TIMELINE-PLACEMENT-IN-LANE",
        "视图里的条目挂在这个视图的某条泳道上（泳道上只有挂着的，住在泳道下面不算，2026-11-16 DV）：摘名、改绑别的层级时，只有拿走的泳道给的位置一起去掉；进了最近删除的泳道给的位置留着，泳道回来时卡片还在原处；读取时不在任何泳道里的位置不显示",
        [Command, Read],
        "命令层用 check_timeline_placement_in_lane / is_entry_in_view_lanes 校验条目在至少一条有效泳道上有有效挂名；membership.remove 与 timeline_view.set_level 按 is_on_stored_view_lane（绑着的层级里存着的泳道，含最近删除里的）决定去掉哪些位置；entry.create 带 parent、entry.move 不给住着的条目写位置；读取时 effective_timeline_placements 过滤不在该视图任何泳道里的位置",
        [
            "v3_timeline_lanes_and_placements_require_lane_membership",
            "a_lane_with_both_switches_holds_only_what_is_hung_on_it",
            "a_lane_deleted_for_good_takes_the_places_only_it_gave",
            "cancellation_keeps_the_place_a_lane_in_recently_deleted_still_gives",
            "fields_and_their_undo_preserve_hidden_data_peer_edits_and_other_books"
        ]
    ),
    inv!(
        "V3-AUTOLINK-NAME-UNIQUE",
        "自动链接的名字和别名唯一（范围：自动链接的条目，即活着、自己的「自动链接」开着的条目，2026-11-24；住在哪、挂在哪、模板都不看）",
        [Command, Read],
        "命令层用 dr_model::v3::check_new_violations 比较改前改后的名字表（AutolinkNames，一遍扫出，只读条目自己的开关），只拒绝这次写入新造成的重名（打开一个条目、按层一起打开都算）；挂名增删、搬家不重算名字表；并发合并产生重名时 resolve_autolink_name_conflicts 按创建时间与 id 保留最早的，其余标出 name_conflict，不挡无关的写入",
        [
            "autolink_names_are_unique_among_the_entries_whose_own_switch_is_on",
            "a_duplicate_name_a_merge_left_blocks_no_unrelated_write_and_a_rename_resolves_it",
            "names_are_unique_among_the_entries_that_link"
        ]
    ),
    inv!(
        "V3-TIMELINE-TARGETS-LIVE",
        "视图绑的层级、刻度位置、标尺钉挂的条目都要在；读取时不在就不显示（绑定读作没绑）",
        [Command, Read],
        "命令层用 dr_model::v3::check_view_level 与 check_timeline_target_live 拒绝指向已删条目；读取时 view_level / effective_timeline_placements 过滤已删条目，effective_timeline_pins 清掉指向已删条目的绑定；彻底删除绑着的层级时 entry.purge 把绑定去掉",
        [
            "v3_timeline_targets_filter_deleted_entries",
            "the_rest_of_the_book_reads_what_the_rules_say"
        ]
    ),
    inv!(
        "V3-CROSS-DOC-ORDER",
        "v3 跨文档写入的先后：先写正文文档（body: / template:），再写书目文档（book:）",
        [Command],
        "plan_entry_write_order 与 check_cross_doc_write_order 保证所有 body:<entry>/<module> 写入先于 book:<id>",
        ["v3_cross_document_writes_put_prose_before_book"]
    ),
    inv!(
        "V3-DOCID-LIBRARY-UNIQUE",
        "文档 id 在库里唯一：条目 id（含默认层级与默认分类）一律新生成 uuidv7，模板正文文档 id 带书 id（template:<书 id>/<模板 id>/<模块 id>），书旁边的三篇文档是 stats:<书 id>、checkpoints:<书 id>、layout:<书 id>，彻底删除一本书不会删掉另一本书的文档",
        [Structure, Command],
        "NovelRootEntries::new 每次生成新的 uuidv7，TemplateId::for_entry_module 包含 book_id，DocId::Stats / DocId::Checkpoints / DocId::Layout 就是书 id，check_doc_ids_unique_across_books 检查跨书文档 id 零碰撞",
        [
            "v3_doc_ids_are_unique_across_books_in_library",
            "two_novel_books_in_one_library_have_disjoint_doc_ids_and_purging_one_keeps_the_other"
        ]
    ),
    inv!(
        "SIDE-DOC-NOT-PROSE",
        "书旁边的三篇文档（stats:<书> 写作日、checkpoints:<书> 快照点清单、layout:<书> 画布坐标）不是正文也不是书目：不编辑、不计字数、不搜索、不导出成书稿、不投待办；属于 id 里的那本书，跟着它导出和彻底删除",
        [Structure, Read],
        "DocKind::Stats / Checkpoints / Layout 没有 ProseProfile、is_book_text 为假；创世确定（meta.v = 1、meta.doc），两台设备各建一篇合并后是同一篇；owns_prose 认它们属于 id 里的书；登记在书名下，按书列文档的导出和清除自动带上",
        [
            "stats_and_checkpoints_are_neither_prose_nor_the_book",
            "a_side_document_refuses_the_bytes_of_another",
            "two_novel_books_in_one_library_have_disjoint_doc_ids_and_purging_one_keeps_the_other"
        ]
    ),
    inv!(
        "SIDE-DOC-QUIET",
        "记写作日（仅在项目开着成书时记）、存快照点、修剪快照点都不写书目文档：书目版本不变，不发书目事件",
        [Command],
        "writing_day.record 在 project.book 关闭时不记录，开启时经 Cx::write_stats 只写 stats:<书>；entry_snapshot.* 在原子事务里只把清单写进 checkpoints:<书>，书目只读；工作区给两篇文档各发自己的事件（WsEvent::Stats / Checkpoints）",
        [
            "writing_days_and_checkpoints_leave_the_book_document_alone",
            "writing_days_dispatch_by_version_preserve_other_books_and_do_not_enter_undo"
        ]
    ),
    inv!(
        "LAYOUT-DOC-QUIET",
        "画布坐标（看板、网格、关系图）和停在哪个 Tab 存在 layout:<书> 小文档里，读写不触碰书目文档：书目版本不变、不发书目事件、不进撤销日志、不参加书目的写入守卫",
        [Structure, Command],
        "layout.put、layout.clear 与 tab.select 经 Cx::write_layout 只写 layout:<书>（<范围>/<摆法> -> 条目 id -> 坐标；tab.id），标记 irreversible，不写 book:<id> 也不跑书目记录守卫；工作区单发 WsEvent::Layout",
        [
            "layout_writes_leave_the_book_document_alone",
            "selecting_a_tab_leaves_the_book_and_undo_alone"
        ]
    ),
    inv!(
        "BOOK-FORMAT-5-ONLY",
        "只开采用关系行的格式 5 书目；旧形状原样拒开，不改不删，也不经同步进来",
        [Command, Read],
        "is_book_doc 校验 BOOK_SCHEMA_VERSION 与 meta.relation_rows；工作区、同步、项目文件用同一个读取门槛",
        [
            "a_book_before_relation_rows_is_refused_as_it_is_and_cannot_arrive_by_sync",
            "old_catalog_and_old_prose_are_refused_without_repair_or_mutation",
            "a_marker_change_that_arrives_before_its_dependency_is_refused_with_it"
        ]
    ),
    inv!(
        "LEVEL-OFF-KEEPS-BELOW",
        "关层级开关不删「下面」的东西：覆盖、归属、主归属、视图的绑定与刻度位置都留着；挂在它上面的记录不看层级开关、只看「收别处的条目」；它住在视图绑着的那一层里时照样是泳道",
        [Structure, Read],
        "开关存在条目上（Entry::level）；挂在上面的记录按 Entry::accepts_members 照常生效，泳道按 is_view_lane 只看住处，覆盖和刻度位置原样留着",
        ["switching_off_keeps_overrides_memberships_lanes_and_placements_for_when_it_is_back"]
    ),
    inv!(
        "ACCEPT-OFF-HIDES-MEMBERS",
        "「收别处的条目」关着时，挂在它上面的记录读作不在，数据留着；再打开就回来",
        [Structure, Read],
        "accept 只读条目自己的覆盖和它的模板，不继承、不看层级开关；filter_valid_memberships 按 accept 过滤，原记录不动；泳道还在，上面没有卡片（2026-12-04）",
        ["accept_off_hides_memberships_without_deleting_them"]
    ),
    inv!(
        "LEVEL-SWITCH-OFF-TRASHES-CHILDREN",
        "下面还住着条目时关层级开关：一次书目提交把住在下面的活条目（含整个子树）放进最近删除，留在原位不挪，已经在最近删除里的不动，一步撤销；单独恢复时若原住处不能住了，落到往上最近一个开着层级的条目下面（没有就是最外层）",
        [Command],
        "entry.set_level 关开关时声明 entries/<id>/level 和 children_of(<id>)，在一次写入里调 EntriesTreeWriterV3::switch_level_off 给下面活着的条目写 deleted_at，登记 entry_history.restore 一步撤销；entry.restore 检查原住处",
        ["switching_level_off_trashes_live_descendants_in_place_and_restores_in_one_step"]
    ),
    inv!(
        "ENTRY-TRASH-TOGETHER",
        "一起进最近删除的条目（住在它下面、删除时间相同）恢复时一起回来、清除时一起清除，在左栏「最近删除」里收在它下面；单独进去的另算一行，能单独恢复、单独清除。单独恢复时原来的住处不能住了，落到往上最近一个开着层级的条目下面，没有就是最外层，那一行的小字事先写的就是这里",
        [Command, Read],
        "dr_model::v3::trashed_with 是 entry.trash、entry.restore、entry.purge 共用的一批（删除时间相同的住在下面的条目），restored_residence 是 entry.restore 落在哪；dr-shell 的 recently_deleted 用同两个函数算左栏「最近删除」的哪行收在哪行下面、小字写的住处",
        [
            "an_entry_goes_with_what_went_in_with_it_and_nothing_else",
            "switching_level_off_trashes_live_descendants_in_place_and_restores_in_one_step",
            "the_section_folds_what_went_in_together_and_names_where_each_row_goes_back"
        ]
    ),
    inv!(
        "ENTRY-PURGE",
        "从最近删除里清除一个条目：只清最近删除里的，连同和它一起进去的；它们的正文文档删掉并记成已清除，同步把清除带到别的设备，旧副本送来不收；快照点、挂名（挂在别处的和别处挂在它上面的）、视图里的泳道和位置、只因它的泳道才有的位置、画布坐标、它的摘录和情节规划都去掉，标尺钉不再绑它；关系的行拿掉它，有一边空了的行跟着删，关系本身留着；清单项投出来的批注跟着那一行没了，别的批注留着、读作找不到原处；别处正文里指向它的链接留着、读作目标不在了；不能撤销，会把它带回来的撤销步骤和历史恢复都作废",
        [Command, Read, Structure],
        "dr-workspace 的 entry.purge：先放掉这些正文文档的槽位（编辑器开着就整次拒绝），一次书目提交里写 Tab 的 gone_title、把单独进去的子条目挪到它原来的住处、删挂名和主归属、视图的泳道位置和标尺钉绑定、摘录和情节规划、投影批注，再 EntriesTreeWriterV3::purge_entries 删树节点并修剪关系行；提交后 Library::purge_doc 删正文（purged_doc 记录随同步走），Cx::release_purged_entries 清 layout:<书>（LayoutTxn::forget_entries，只在这一步回收）和 checkpoints:<书> 里它的清单，journal.forget_record 让会把它带回来的步骤作废，cx.irreversible；entry_history.restore 遇到书里已经没有的条目报找不到",
        [
            "only_an_entry_in_recently_deleted_is_purged",
            "an_entry_goes_with_what_went_in_with_it_and_nothing_else",
            "the_rest_of_the_book_reads_what_the_rules_say",
            "a_lane_deleted_for_good_takes_the_places_only_it_gave",
            "its_patches_and_plot_grids_go_with_it",
            "a_purged_entry_does_not_come_back_through_undo_or_entry_history",
            "a_purge_reaches_another_device_and_old_copies_stay_out"
        ]
    ),
    inv!(
        "TAB-KEEPS-GONE-NAME",
        "挂的条目被彻底清除以后，Tab 照样叫原来的名字（kernel-v5 第 5 节）：清除的同一步把名字记进挂着它的 Tab",
        [Command, Read],
        "entry.purge 在书目提交里给挂着它的每个 Tab 写 gone_title（ProjectWriterV3::tab_gone_title）；读取时 dr-shell 的 tabs::tab_name、帮手的结构说明、tab.remove／tab.move 的效果名在条目不在书里时用它",
        [
            "the_rest_of_the_book_reads_what_the_rules_say",
            "a_lane_deleted_for_good_takes_the_places_only_it_gave",
            "a_tab_on_an_entry_deleted_for_good_keeps_its_name"
        ]
    ),
    inv!(
        "LEVEL-DEFAULT-FROM-TEMPLATE",
        "新条目的开关取模板的默认值；之后模板怎么改、条目换什么模板，都不动已有条目的开关",
        [Structure, Command],
        "开关存在条目上；只有 entry.create（取 EntryTemplate::level，可显式覆盖）和 entry.set_level 写它",
        ["the_switch_starts_from_the_template_and_never_follows_it_afterwards"]
    ),
    inv!(
        "MANUSCRIPT-OWN-PROSE-FIRST",
        "成书没有起点，总是从根读：照住处先序走整棵树（层级开着时先住在下面的，按文件夹的手动先后、在视图里时按刻度；收别处的条目开着时再挂着的），每个条目先给出自己 in_book 开着的正文，再走它下面的；回收站里的连同下面都不算；App 不给成书里的条目编号",
        [Structure, Read],
        "BookStructureV3::book_sequence 用 FlattenFrom::Root 调同一个读取器 sequence（导出、全书字数、挂成书的 Tab、书架都用它）；书里旧的 project.book.root 读的时候不管",
        ["the_manuscript_sequence_puts_each_entrys_own_book_prose_before_what_lives_under_it"]
    ),
    inv!(
        "FLATTEN-MEMBERS-ONCE",
        "成书序列和整书视图共用同一个读法：从根或一个条目出发时，每个节点下先走住在下面的（层级开着时）、再走挂进来的（收别处的条目开着时）；从视图或视图里的一条泳道出发时沿刻度取泳道里的条目；每个条目只出现一次",
        [Structure, Read],
        "BookStructureV3::sequence(FlattenFrom, in_book_only) 用已访问集合挡住重复和环，整书视图（任意 FlattenFrom）与成书序列（FlattenFrom::Root、in_book_only = true）是同一个读法",
        ["flattening_a_lane_reads_its_members_in_lane_order_once_and_leaves_the_manuscript_alone"]
    ),
    inv!(
        "TAB-MOUNT-VALID",
        "Tab 挂的是根、一个活着的开着层级或「收别处的条目」的条目，或成书序列（项目开着成书时）；Tab 不能挂视图（2026-11-16 DV）：命令层预防；读取时不满足就显示为失效（书里存着的挂视图的 Tab 视图还在也读作不在），数据留着",
        [Command, Read],
        "命令层用 dr_model::v3::check_tab_mount 校验 Tab 挂载，挂视图一律拒绝；模板格式的 TemplateTabMount 没有 view 一种，另存时挂视图的 Tab 不进模板；读取时保留原记录并标出 mount_valid = false",
        [
            "v5_flatten_starts_and_tab_mounts_validate_all_four_kinds",
            "project_tabs_mount_three_targets_and_keep_invalid_mounts",
            "a_tab_cannot_mount_a_view_and_an_old_one_reads_gone",
            "saving_a_project_with_a_tab_on_a_view_leaves_that_tab_out",
            "a_tab_on_a_view_or_a_view_bound_to_something_not_a_level_is_refused"
        ]
    ),
    inv!(
        "TAB-MOUNT-ONCE",
        "同一样东西只挂一个 Tab：命令层预防（挂第二次被拒，说明是哪个 Tab 挂着）；两台设备同时挂上同一样，合并以后读取只留 (pos, id) 排在前面的那个，数据留着",
        [Command, Read],
        "tab.put 用 dr_model::v3::check_tab_mount_once 对照读出来的 Tab（含「全部」）拒绝；读取时 dr_model::v3::shown_project_tabs 按 (pos, id) 排好后只留每种挂载的第一个；tab.remove 一并删掉存着的、挂同一样的重复记录",
        [
            "shown_tabs_keep_the_first_of_each_mount_and_always_have_all_first",
            "a_mount_goes_on_one_tab_and_the_root_tab_stays",
            "two_devices_mounting_one_entry_read_one_tab"
        ]
    ),
    inv!(
        "TAB-ROOT-ALWAYS",
        "挂根的「全部」一直有一个：用固定的 id；项目里没存它时读取补上一个、排在最前，tab.move 动它时才写进书里；删不掉",
        [Command, Read],
        "dr_model::v3::ALL_TAB_ID；shown_project_tabs 在没有挂根的 Tab 时补一个、位置在最前且只由 Tab 本身算出；写书模板、apply_project_template 和 ProjectTemplate::with_fresh_ids 都带上它；tab.remove 用 check_tab_removable 拒绝",
        [
            "shown_tabs_keep_the_first_of_each_mount_and_always_have_all_first",
            "a_mount_goes_on_one_tab_and_the_root_tab_stays",
            "a_book_without_all_reads_it_first_and_stores_it_once_moved"
        ]
    ),
    inv!(
        "VIEW-LANE-MEMBERS-PLACED",
        "视图里每条泳道上的每个条目（挂着的；2026-11-16 起住着的不算）都有刻度位置：命令层在条目挂上来、泳道进视图（搬进绑着的层级、视图改绑这一层、新建绑这一层的视图）或泳道打开「收别处的条目」时自动落到刻度末尾，且泳道在视图里时不读不写归属上的 pos；读取时没有刻度位置的排在最后，泳道页按参考视图刻度排",
        [Command, Read],
        "membership.add、entry.create（带 host）、entry.move、entry.update、timeline_view.place、timeline_view.set_level、timeline_view.put 用 timeline_scale_end 给未落位的挂名成员补在刻度末尾（membership::place_unplaced_lane_members），对在视图里的宿主不写 pos；BookStructureV3::lane_members_order 按它所在的第一个视图的刻度排，无位置的排在最后",
        [
            "lane_members_order_follows_reference_view_scale_and_places_unpositioned_last",
            "joining_a_lane_or_adding_a_lane_to_a_view_places_members_at_scale_end_without_pos",
            "binding_a_level_on_an_empty_view_undo_redo_and_reopen_agree"
        ]
    ),
    inv!(
        "VIEW-LANE-CARDS-APART",
        "同一条泳道上的卡片不叠在一起：后一张的起点不早于前一张的末尾（起点加长度，没记长度的算 4；挨着可以）。命令把一张卡放下、拉长、挂到又一条泳道上，或让条目、泳道回到视图里时，被它压到的卡往右让，让到有空为止，同一次提交、一步撤销；落在一张卡前半的排在它前面，落在后半的紧跟在它后面。书里已经存着的重叠（两台设备合并出来的、旧数据）读的时候照同一条规则错开画，不写回，等下一次改这个视图时一起落好。导入 0.1 时整条刻度一起拉开",
        [Command, Read],
        "dr_model::v3::settle_timeline_cards 是唯一的规则：命令层在 timeline_view.place/put/create_from_level/set_level/set_lane_hidden/restore_hidden_lanes、membership.add、entry.create/update/move/restore 与 template 打开「收别处的条目」的同一次提交里用它（timeline::apart::Scales），底栏画卡片、缩略图和落点也用它（dr-view-timeline 的 model::cards）；0.1 导入用 open_timeline_scale，刻度上靠后的卡和标尺钉一起后移",
        [
            "cards_of_a_lane_never_overlap_and_only_make_way_to_the_right",
            "a_card_put_on_another_makes_it_and_the_ones_it_reaches_make_way",
            "a_card_on_two_lanes_carries_the_push_across",
            "an_overlap_in_the_book_is_put_right_by_the_next_edit_of_its_view",
            "a_crowded_storyline_opens_the_scale_for_everything_after_it"
        ]
    ),
    inv!(
        "VIEW-LANE-EXIT-RESTORES-ORDER",
        "泳道进出视图不打乱挂在它上面的条目的先后：进第一个视图时按归属的手动先后落位；离开最后一个没删的视图（搬出绑着的层级、视图改绑别的层级、删视图）时把刻度上的先后写回归属的 pos，同一次提交、一步撤销；还在别的视图里时不写。住在泳道下面的条目不上刻度，文件夹里的手动先后一直是它自己的（2026-11-16 DV 删了「住着的写回文件夹里的先后」和契约 VIEW-FOLDER-ORDER-FROM-SCALE）",
        [Command],
        "timeline_view.set_level、timeline_view.put 与 entry.move 按归属的手动先后给挂着的条目落位；timeline_view.set_level、timeline_view.put、timeline_view.delete 与 entry.move 在泳道离开最后一个视图时写回归属的 pos（timeline::exit_writebacks），登记恢复键一步撤销",
        [
            "lane_entering_and_leaving_views_preserves_order_and_undoes_in_one_step",
            "a_lane_with_both_switches_holds_only_what_is_hung_on_it",
            "a_lane_leaving_its_last_view_by_a_new_binding_writes_its_order_back_in_one_undo"
        ]
    ),
    inv!(
        "WORKING-COPY-LOCAL",
        "编辑模板的工作区是一个只在这台设备上的临时项目：不进项目列表（全部项目、项目卡片、切项目的下拉、启动时打开的上次的项目），不记写作日；它的文档、文件字节和清除记录都不同步；它的每一次写入都照另存提取、覆盖它在编辑的那一份模板，模板自己的来历照原来的",
        [Command, Read],
        "dr_store::Library::keep_local 在写第一篇文档之前给书打标记，同步的几张单子（docs_with_local_changes、export_for_upload、syncable_docs、docs_to_register、purged_docs、purges_to_upload、assets_pending_upload）都不列它；book.list、book.shelf 不列它，writing_day.record 跳过它；工作区的保存器听书库事件，把写入合并以后调 project_template.save 的同一条提取覆盖模板",
        [
            "a_working_copy_is_made_like_a_project_and_kept_out_of_the_lists",
            "a_working_copy_records_no_writing_day",
            "every_write_in_a_working_copy_lands_in_its_template",
            "a_working_copy_uploads_no_document_asset_or_purge"
        ]
    ),
    inv!(
        "COMMENT-PART-IN-MODULE",
        "批注的「哪一处」（part）属于它说的那个模块（字段记 id 不记名字），或直接框在素材库文件上",
        [Command, Read],
        "comment.create 用 check_comment_part_kind 并核对条目当前模板里的字段 id、键值行、情节规划格子、补丁、媒体文件与正文嵌入（直接挂在 asset 上只接受空或 region）；读取时 BookViewV3 与 comment.list 找不到原处即标 target_missing / unlocated = true",
        [
            "comment_parts_validate_against_modules_and_degrade_to_unlocated",
            "field_rename_keeps_comment_on_field_id",
            "asset_direct_region_comments_survive_reopen"
        ]
    ),
    inv!(
        "MEDIA-AND-EMBED-ASSET-EXISTS",
        "媒体模块里的文件、正文嵌入指向的文件都在素材库且未删除；读取时不在或已删就显示占位",
        [Command, Read],
        "命令层在 module.put_media 校验 asset 在素材库且未进最近删除；读取时 module.read 与正文嵌入照实暴露缺失或已删的 asset（missing = true 或 missing_embeds），由界面显示占位，恢复后重新显示",
        [
            "media_items_and_prose_embeds_require_registered_assets_and_tolerate_missing_on_read",
            "asset_library_keeps_unreferenced_and_tracks_usages_trash_restore_purge"
        ]
    ),
];

pub const DIVERGENCES: &[Divergence] = &[
    Divergence {
        id: "DIV-TRASH-RELATIONS",
        topic: "删掉（进废纸篓）章节、构想、要素、分类、故事线时，它的关系怎么办",
        ui: "照删，并把它的关系永久删掉；恢复时关系不回来",
        agent: "还有关系就拒绝删除，要先删关系",
        legacy: &[
            "src/renderer/usecase/useBookNode.ts:596-660",
            "src/renderer/usecase/entity-relation-cleanup.ts:37-66",
            "src/renderer/usecase/useBookElement.ts:487-501",
            "src/renderer/usecase/useElementCategory.ts:309-318",
            "src/renderer/usecase/useStoryline.ts:559-569",
            "src/renderer/lib/agent/runtime/drifting-structural-write-strategy.ts:1406-1432",
        ],
        proposal: "canonical 条目回收不拒绝；关系原值保留，读取时隐藏已回收端点，恢复后重新显示；整书彻底删除沿用共享文档和资源隔离协议",
        status: "已统一（canonical v3，2026-11-10）：按同一条已合入命令执行",
        tests: &[
            "v3_entry_trash_hides_relations_and_unlocates_comments_and_undo_restores_after_reopen",
        ],
    },
    Divergence {
        id: "DIV-TRASH-COMMENTS",
        topic: "删掉一个对象时，挂在它上面的批注和待办怎么办",
        ui: "照删，批注留着",
        agent: "还有批注或待办指向它就拒绝删除",
        legacy: &[
            "src/renderer/usecase/useBookNode.ts:596-660",
            "src/renderer/lib/agent/runtime/drifting-structural-write-strategy.ts:1434-1457",
        ],
        proposal: "canonical 条目回收保留批注目标与正文，读取时标 target_missing；恢复后重新定位，不运行旧固定域级联命令",
        status: "已统一（canonical v3，2026-11-10）：按同一条已合入命令执行",
        tests: &[
            "v3_entry_trash_hides_relations_and_unlocates_comments_and_undo_restores_after_reopen",
        ],
    },
    Divergence {
        id: "DIV-RELTYPE-DELETE",
        topic: "删掉还在用的关系类型",
        ui: "删类型时连带删掉用它的全部关系",
        agent: "还有关系用它就拒绝",
        legacy: &[
            "src/renderer/usecase/useEntityRelationTypes.ts:118-133",
            "src/renderer/lib/agent/runtime/drifting-structural-write-strategy.ts:1399-1405",
        ],
        proposal: "删除定义和属于它的行是一笔写入，可一步撤销",
        status: "已统一（canonical v3，2026-11-10）：按同一条已合入命令执行",
        tests: &["deleting_the_last_row_and_its_linked_description_undoes_in_one_step"],
    },
];

/// How many contracts [`INVARIANTS`] lists.
pub const ACTIVE_CONTRACTS: usize = 94;

/// Invariants nothing tests yet, and why. The checklist's test keeps this
/// list exact: an untested rule must be named here, and a rule that gains a
/// test must leave it.
pub const NOT_YET_TESTED: &[(&str, &str)] = &[];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn invariant_ids_are_unique_and_every_rule_says_how_it_holds() {
        let mut ids = HashSet::new();
        for i in INVARIANTS {
            assert!(ids.insert(i.id), "duplicate id {}", i.id);
            assert!(!i.holds_by.is_empty(), "{} names no mechanism", i.id);
            assert!(!i.rule.is_empty() && !i.how.is_empty(), "{}", i.id);
        }
        // Every `check` predicate names an invariant that exists.
        for id in ["NAME-NONEMPTY", "AST-SHAPE", "PLOT-GRID"] {
            assert!(ids.contains(id), "{id}");
        }
    }

    #[test]
    fn every_rule_is_tested_or_says_why_not() {
        let untested: Vec<&str> = INVARIANTS
            .iter()
            .filter(|i| i.tests.is_empty())
            .map(|i| i.id)
            .collect();
        let listed: Vec<&str> = NOT_YET_TESTED.iter().map(|(id, _)| *id).collect();
        assert_eq!(
            untested, listed,
            "NOT_YET_TESTED must name exactly the untested rules"
        );
    }

    #[test]
    fn contracts_leave_only_by_a_recorded_retirement() {
        // A contract is retired by a recorded decision (the cutover's are
        // named in `docs/rust-rewrite/v3-cutover.md` and the relation-row
        // replacements in `docs/rust-rewrite/kernel-v5.md`). Adding or
        // retiring one changes this count with it.
        assert_eq!(INVARIANTS.len(), ACTIVE_CONTRACTS);
        let by = |m: Mechanism| {
            INVARIANTS
                .iter()
                .filter(|i| i.holds_by.contains(&m))
                .count()
        };
        for m in [Command, Read, Repair, Structure] {
            assert!(by(m) > 0, "{m:?}");
        }
    }

    #[test]
    fn every_divergence_is_unified_with_tests() {
        let mut ids = HashSet::new();
        for d in DIVERGENCES {
            assert!(ids.insert(d.id), "duplicate {}", d.id);
            assert!(d.id.starts_with("DIV-"));
            assert!(!d.ui.is_empty() && !d.agent.is_empty() && !d.proposal.is_empty());
            assert!(!d.legacy.is_empty(), "{} cites no source", d.id);
            assert!(d.status.starts_with("已统一"), "{}", d.id);
            assert!(!d.tests.is_empty(), "{} names no test", d.id);
        }
    }
}
