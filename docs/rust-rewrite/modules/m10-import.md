# M10 旧库导入

> 2026-12-13　未完成导入按整批源快照指纹恢复。正文回执核对目标库实际存储的段落。详见[恢复与同步](../recovery-and-sync.md)。下文的交回记录保留当时的状态。

**2026-11-18，RI。** 0.1 迁入时保留自建关系的名字、描述和方向。文本笔记和章、要素之间的内置「关联」配对进入普通关系「关联」。关系按源端创建时间落行，旧角色、颜色、端点种类与关联原值保存在 `import_original`。内置类型和图片、PDF、批注、待办、补丁等端点的丢弃数写进回执。批注和待办文字按条目名及别名补入链接，清单和标记带入所在正文行的链接。

> 2026-11-15 项目也是模板（内核 v5）更新：0.1 导入目标已切到书格式 5（`reimport-v5-`、内核续传标记 `5:<sha256>`），未完成的 `reimport-v3-`／`reimport-v4-` 目录保留并拒绝续传；笔记进入最外层「文本素材」层级，图片和 PDF 进入素材库同名素材夹（含同字节合并后保留的第二个空素材夹），正文指向图片／PDF 的链接与嵌入全部保留并跟随合并后的文件 id，0.1 素材上的说明与出处（生成的图片、换下的立绘）导入为目标上的「已解决」普通批注（审阅栏按「未解决」筛不显示），所有正文里的清单项按 `(文档, 块)` 投出「清单」批注，批注不带优先级，故事线关闭层级开关并开启「收别处的条目」，`summary.md` 已同步为格式 5 映射与核对口径。规范见 [项目也是模板（内核 v5）](../kernel-v5.md) §13、§15 #19、§18 与 [统一条目（内核 v4）](../kernel-v4.md)。下文历史交回记录保留其原语境。

2026-11-07，第一、第二个里程碑；2026-11-08，第三个里程碑（导入界面）、第四个里程碑（认领身份、取消、自动找旧库、真窗口验收）和第五个里程碑（没导完的提醒、多窗口）；同日第六个里程碑（旧模版写成模版文档）。计划见 [modules.md 的 M10](../modules.md#阶段-2写作闭环)，依据是 [P0-E 的结论和规格草稿](../spikes/p0-e-import.md)。导入本身在 `next/crates/dr-import-v1/`（不依赖 GPUI，不依赖 yrs / Yjs），界面在 `next/crates/dr-view-import/`；旧版这一侧只改了交接（`src/renderer/services/v2-handoff/`，[docs/v2-handoff.md](../../v2-handoff.md)）。测量证据在 [acceptance/m10-m4-import.json](../acceptance/m10-m4-import.json)（F8 的新格式，第四个里程碑重测），截图在 [m10/](m10/)。

## App 自己起的名字跟着界面语言（2027-01-01）

从 0.1 导入的书和两本示例书，里面 App 自己起的名字原来不管界面是什么语言都是简体中文：书稿、构想、要素、故事线这些层级，条目模板、模块、字段、「新建章节」这类命令，视图，写给 Agent 的话，还有「文本素材」「未归属」「未分类」「关联」。新建的书从 2026-12-29 起已经照界面语言写，这两条路没跟上。

- 现在照写入那一刻的界面语言写，九种语言。模板里的名字和新建项目是同一份（`dr_doc::v3::novel_project_template_in`）；只有导入才有的四个名字在 `dr-samples/src/v3/names.json`，用的是 0.1 自己的译名。写进去以后就是作者自己的，再换界面语言不跟着变。
- 语言是 `MappingChoices::names`（`named_in(语言代码)`）。没有就是简体中文，映射键和原来一样，所以命令行、种子和已经开始的导入不受影响。中断的导入接着用开始时的语言。
- 每个历史版本里的名字也是这一种语言：历史快照按那个版本的模板显示模块名，只在最后改名不够。
- 作者自己起的名字一个不动。作者已经有一种和「关联」同名的关系时（按那种语言的名字比），并进那一种。
- 旧版素材的出处转成的批注（「模型」「提示词」「生成时间」这几行）也照这个语言写，句子在 `dr-i18n` 的 `import.v1.image_record`。`summary.md` 是给排查用的记录，照旧是中文。
- 示例书的标记记着写入时的语言，「没人写过字」照那种语言重新排一遍再比。
- 回归：`dr-import-v1/tests/v3_import.rs::an_imported_book_has_the_apps_own_names_in_the_interface_language`、`receipt.rs::the_sentences_name_what_the_book_calls_them`、`dr-samples/tests/v3.rs::the_apps_own_names_in_a_sample_are_in_the_interface_language`、`dr-samples/tests/built_in.rs::samples_in_another_language_are_known_again`。

## 用真实的 0.1 库重测：一处永远拦住、一处书目越滚越大（2026-12-25）

作者 12-25 让拿本机的 0.1 库测桌面端迁移。拿的是副本，原库只复制、没有打开。六份库（正式版的本机库和两个账号库，开发版的三个，其中一个是空的）：14 本书、1100 篇正文、248 条历史快照、32 个文件。先用 0.1 自己的交接代码跑过副本，再导入，再和 0.1 从 Yjs 读出的真值逐篇比。

### 结果

- **1100 篇正文和真值一字不差**，248 条历史快照都能列出、正文对得上，32 个文件都带过来了，没有要作者选映射的，默认处理一条没用上。
- **闸门没有放过一篇错的**：没交接过就导，判成「最新」的正文没有一篇和 Yjs 不同；真落后的 5 篇都在它列出来的里面。
- 开发版最老的那份库要勾「仍然导入」：同步留着 1 个没解决的冲突和 23 个隔离对象（`sync`）。正文一篇可疑的都没有。

### 修了的

| # | 现象 | 原因 | 现在 |
| --- | --- | --- | --- |
| 1 | 开发版的一份库**永远被拦住**：照提示用 0.1 打开再退出，多少次都一样 | 一章删之前改过。0.1 的交接写不了回收站里的章（`persistNodeProseProjectionInTransaction` 只认没删的），每次都失败，这一篇永远没有凭证 | 交接过的库，拦不拦不再看回收站里的章和构想（`Gate::trashed`，`ProseOwner::trashed_node`）。它们照缓存导入，导入摘要照旧说「有 N 篇照缓存导入，可能少了最后几秒的字」，回执和 `summary.md` 照旧列出。没交接过的库照旧拦。0.1 的交接也修了：回收站里的章只刷新缓存、照样盖章（[v2-handoff.md](../../v2-handoff.md)），下一个 0.1 起有凭证 |
| 2 | 157 条历史快照的库，导完一本书的书目文档有 **5.1 MB**，导入时大半时间花在这里 | 每条历史都把整份书目重放一遍（`sync_catalog`），重放时先清空每个条目、归属、位置、标尺钉再写回去，没变的也写。文档随「历史条数 × 条目数」长，每次打开都要读、每台设备都要同步 | 只写变了的：条目写完才清掉这一版没有的值（`Put::settle`），归属、位置、标尺钉和模板的初始行按差别增删。同一份书目再同步一遍，一个操作都不写 |

第 2 条同时少读了树：整份重放时条目的索引只读一次（`EntriesTreeWriterV3::indexed`），原来每写一个条目读一次整棵树。

| 同一份库（3 本书、297 篇、157 条历史） | 原来 | 现在 |
| --- | --- | --- |
| 最大那本的书目文档 | 5121 KB | 176 KB |
| 整次导入（同一台机器，正式版编译） | 38.1 秒 | 17.5 秒 |

别的库的书目原来就小，现在 33 到 170 KB。

### 真窗口

两份合成样本（`m10-fixtures.test.ts` 的 `sample-wide`、`sample-damaged`），正式窗口从头走到尾：第一次开书架自己列出旧库 → 选它 → 确认 → 导入 → 摘要 → 书架 → 打开《阿Q正传》看主页、第一章、人物。`sample-damaged` 里有删之前改过的章，原来会停在闸门，现在直接导入，摘要里「有 1 篇照缓存导入」。`m10-fixtures.test.ts` 照 alpha.16 留下的样子造这一章（刷新前的缓存、没有凭证）。

顺手修了书架左下「导入项目」「导入」下面那行小字：行高等于字号，`.driftingproject` 的 g 被裁掉尾巴；热力图右边的书名同样的裁法，也改了。

### 还要一个新的 0.1

**已发布的 0.1（到 alpha.16）还有一种情况会一直被拦：** 交接核对过以后，同步把缓存重写了一遍（字一样，属性的顺序或默认值不同），版本号没变，哈希对不上。真实的账号库里就有 3 篇。0.1 从 `3522f23fc` 起会重新核对，但这个提交在 alpha.16 之后，还没有发布；alpha.16 只看版本号变没变，再打开多少次都不管这几篇。导入这边不放行：版本号没变、内容变了，它分不清是换了顺序还是真的不同。所以新版发布以前要先发一个带这两处修正的 0.1（[发布步骤](../release-handover.md#发布顺序) 3½）。

顺带：被拦时那颗「下载旧版的最后一版」现在开的是仓库的 Releases 最新页，新版一发布，那就是新版自己。换成最后一个 0.1 的页面写进了发布步骤第 4 步，`script/check-release` 会卡住没换的。

### 测试

| 测试 | 内容 |
| --- | --- |
| `gate::tests::a_trashed_chapter_does_not_stop_a_handed_off_library` | 三种可疑的回收站章都不拦交接过的库，没交接过的照拦；还在书里的章照拦 |
| `tests/import.rs::a_chapter_edited_and_then_deleted_does_not_stop_the_import` | 真库结构：改过没盖章的章，在书里拦，进了回收站不拦，回执记着它照缓存导入 |
| `tests/history_checkpoints.rs::a_history_row_adds_only_what_it_changed_to_the_book` | 多 40 条历史，书目文档只多这 40 条改的 |
| `dr-samples/tests/v3.rs::syncing_the_same_catalogue_again_writes_nothing` | 两本样书的书目再同步一遍，文档版本不动 |
| `handoff.integration.test.ts`「vouches for a chapter edited and then deleted…」（0.1） | 回收站里的章刷新缓存、盖章，章还在回收站，字数依据不动 |

## 立绘按要素名起名、批注里的拉丁名字按词边界链（2026-12-04，r1204b A）

作者 12-04 对两条推荐答「都按推荐」：

- **立绘按要素名起名。** 0.1 的文件没有自己的名字，素材库里一个文件的名字原来取它的素材的标题（第一个有标题的素材）；只当立绘用、没有素材的文件就没有名字，在素材库最上面显示成两张没名字的图（《傲慢与偏见》样书的伊丽莎白、达西就是这样）。现在接着往下找：还没名字、又是某个要素的立绘的，用那个要素的名字（几个要素共用一张时，先看还在的、再看先建的，和名字归属一样）。已经有名字的（素材的标题）不改；别的文件不动；位置照旧（在素材库最上层）。做在和样书共用的转换里（`dr-samples/src/v3/catalog.rs` 的 `copy_rest`），所以样书和导入一致。测试：`dr-import-v1/tests/v3_import.rs` 的 `a_portrait_without_a_name_is_named_after_its_element`（源库字节和修改时间不变、没名字的立绘叫要素名、有素材标题的立绘仍叫素材标题、其余文件名逐个等于 0.1 里素材的标题），样书那边是 `dr-samples/tests/built_in.rs` 的 `pride_and_prejudice_has_the_portraits_plate_notes_folder_and_letters_of_0_1`。
- **批注里的拉丁名字按词边界链。** 导入时批注的链接是按名字重算的（`plan_book_text`），共用的匹配器 12-04 起拉丁名字只在词边界上匹配（[dr-text-index.md](../foundations/dr-text-index.md#人物自动链接匹配器)），所以新导入的书里「Elizabeth」不再被别名「Eliza」链上。正文里的链接照 0.1 存的原样搬，不重算：0.1 打字时自动链接不看词边界，作者在 0.1 里打出来的这类链接会原样带过来（见交回报告「等作者的事」）。

## 导入确认框的标题与列表省略号（2026-11-24 SM；2026-12-02 收尾）

导入前那个确认框（选好旧库以后、按「导入到新库」之前那一个）原来叫「重新导入到新库」，第一次导入也这么叫。作者 2026-11-23 定去掉「重新」：标题和按钮一样叫「导入到新库」，九种语言都改了（`import.v3.title`，取 `import.v3.start` 的同一句话）。2026-12-02 顺手收尾 `dr-ui` 的 `Dialog` 正文容器加 `.min_w_0()` 与 `dr-view-import/src/view.rs` 列表行长文件夹名／长书名单行 `.truncate()` 省略号截断，右侧计数与时间列 `.flex_none().whitespace_nowrap()` 不被挤折。

代码里没有「第一次导入」和「真的重新导入」两种说法：从列表里点一个库、自己选文件夹、通知里的「接着导入」，都走 `LegacyImport::configure` 到同一个确认框、同一个键，所以全都叫「导入到新库」。测试 `import_confirmation_is_titled_as_its_button_in_all_nine_languages`（`dr-view-import/tests/import.rs`）核对九种语言里标题和按钮是同一句话、中文是「导入到新库」。

## 0.1 的历史快照进条目的「历史快照」（2026-11-21）

### 做了什么（大白话）

- **起因。** 导入早就把 0.1 的每一行历史快照写进了新文档：正文的每一版用旧行的时间提交，打成存储层的历史标签；书目文档在对应的那一版上带着这一行的标题、梗概等字段（见下文「历史快照」）。可格式 5 的「历史快照」（条目悬停卡上那一项，`dr_view_history::EntryHistoryDialog`）读的不是这些标签，是 `checkpoints:<书>` 里的条目快照点。所以导入以后，每一章、每个要素的历史都是空的。当天早上在真窗口量的：真实 0.1 代码写出的库里 14 个对象、各 3 行历史，`entry_snapshot.list` 全是 0。
- **现在。** 导入给每一行有正文版本的历史快照写一个条目快照点（`dr-import-v1/src/checkpoints.rs`）。对话框一行没改，就能列出来（时间是旧行的时间，标题是当时的标题）、预览、恢复。同一份真实 0.1 代码写出的库：42 行，42 个点，导入自己的核对 42 个都对，逐个恢复 42 个都成功。
- 存储层的历史标签照旧写（见下文「历史快照」里「条目快照点」一节最后一条）。

### 导入的点是什么、不是什么

- **记了什么。** 条目是 0.1 对象变成的那个条目。时间是旧行的 `created_at`，标题是那一版书目里条目的标题。书目版本是带着这一行字段的那一版，就是历史标签记的那一版。正文：这一行回放出的那一版；条目别的正文 0.1 没留历史，用导入时的版本。
- **恢复带回什么。** 这一行的正文，加上 0.1 在这一行旁边记的字段：章节和构想的标题、梗概、状态，要素的名字、别名、梗概、分组、事实，故事线的名字、梗概、事实，分类的名字，笔记的标题。恢复前照常先存一个「恢复前」的点，也能撤销。
- **不带回什么。** 0.1 没记的东西，比如条目住在哪、在哪条故事线上、新版才有的字段和模块，在那一版里都是导入时的样子，恢复以后还是导入时的样子。0.1 自己恢复也不动它们。只有一点不同：导入以后在新版里改过这些，恢复导入的点会把它们放回导入时的样子。这和恢复任何一个更早的点一样，改过的样子在「恢复前」那个点里。
- **分类的模板字段不跟着恢复。** 0.1 把它记在分类上；新版里它是这本书的条目模板，不归条目所有。新版的恢复本来就不动模板，预览里照样能看到当时的定义（m09「共享模板的历史定义只供预览」）。
- **一行没带某个字段时**，那一版里这个字段是这个对象前面最近一行的值；前面没有，就是导入时的值。0.1 的快照服务从第一版起，同一种对象每一行都记同一组字段（对过 0.1 的源码历史），所以真实数据里只有导入的默认处理改过的行会这样：`incompatible-history-node-status` 去掉了状态，`unreadable-history-metadata` 整行字段不回放。测试库里有一行只带标题的章，是测这条规矩的，不是 0.1 写得出的样子。

### 当时的分组已经没有了：要素留在现在的分组里（2026-11-24 改）

要素当时在 0.1 的某个分组里（比如「未庄」），而这个分组现在一个要素都没有了，导入完的书里也就没有这个分组。回放时那一版的书目里有它。原来恢复这样一个点时，`entry_snapshot.restore` 在写之前就拒绝（「parent … does not exist」，对话框显示「恢复失败」）。

作者 2026-11-23 定（「都按推荐」）：住处不在了，就留在现在的地方，其余照常恢复，对所有的点都这样。现在恢复这样一个点，带回这一行的正文、名字、别名、梗概和事实，要素留在它现在住的分组里、现在的先后位置；恢复前照常存一个点，一步能撤。规则和还会拒绝的几种见 [m09「恢复时原来住的地方没了」](m09-history.md#恢复时原来住的地方没了留在现在的地方2026-11-24sr)。回执里照旧记 `history-checkpoint-place-gone` 的个数，意思变成「这些点恢复时要素留在原地」。那份真实 0.1 代码写出的库里没有这种情况（要素都没分组）。

### 测试

| 测试 | 内容 |
| --- | --- |
| `tests/history_checkpoints.rs`（6） | 合成 0.1 库加了历史（`v3_fixture::build_history`：章两行加一行没预览、要素两行、构想、故事线两行（后一行和现在一样）、分类、笔记、最近删除里的章）：11 行，10 个点，1 行跳过并记进回执；每个条目的点、顺序、时间、标题、种类、正文清单、预览里的字和字段都逐个对；恢复章、故事线、构想、笔记、删掉的章、分类和分组还在的要素，正文和字段回来，住处和故事线不动，分类的模板不动，「恢复前」的点在最上面、能恢复回去；分组已不在的要素的旧点能恢复，要素留在现在的分组和位置，一步撤销回到恢复前（2026-11-24 起；之前断言的是恢复被拒、什么都没改）；后台补第一个点不碰有历史的条目，退出时存的点排在导入的点上面，和最近一行一样的故事线不多存，再存一次也不修剪导入的点；在回放历史时停、写完点以后停，两种续传都写出同样的 10 个点，后一种文档和停之前一样，续传以后能恢复；丢失检查数出 11 行，删掉一个点就点名那一行，回执里写了原因就算有交代 |
| `tests/v3_import.rs`、`tests/import.rs`（改） | `compare` 原来断言 `checkpoints:<书>` 只有创世提交，改成：点和历史标签一一对上（时间、正文版本、书目版本），每个都站得住、指纹和历史内容相符，文档只有创世和导入者写过；零写作日的那一例同时删掉历史，照旧断言只有创世提交；两个新库各导一遍时 `checkpoints:<书>` 不再比字节，比清单除指纹和校验和以外的每一项，各自验指纹；照常修剪标签时点照样在；续传以后点的文档不变 |
| `tests/catalog.rs`（改） | 多数一行 `entity_snapshot_history (checkpoint)`，3 行都带过来 |

### 真窗口

`crates/dr-cli/scenarios/import-history.json`（副屏 `DRIFTING_WINDOW_DISPLAY=secondary`，场景自己的合成 profile，英文界面）：在普通导入对话框里导入合成 0.1 库 `sample-v3`，打开那一章，从左栏卡片的悬停卡点「Snapshot history」。2026-11-21 最后一版 55 步全过、0 步待定（之前两遍 52 步也全过，后来按 dr-cli 的规矩改成退出后重开再查、最后退出）：

- 列表是「10/02 17:30 · 第一章 序」「10/01 16:00 · 第一章」，0.1 的两行，时间按这台机器的时区；
- 点开旧的那个，预览是当时的正文「第一章／我要给阿Q做正传。」、写作状态 draft、梗概「初稿梗概」，这时正文没变；
- 「Restore…」再「Confirm overwrite current version」：正文、标题、梗概都是旧的，列表最上面多了「恢复前」那个点，页面上是旧的字；
- 退出以后列表是：退出时存的点、恢复前的点、两个 0.1 的点（导入的点没被修剪）。

2026-11-24（SR）在章的恢复后面加了一段：要素「阿Q」唯一的 0.1 点 `h-3` 记着它在 0.1 分组「未庄」里，导入完的书里没有这个分组。从「要素」Tab 里它的卡片的悬停卡打开「Snapshot history」，点那一行、「Restore…」「Confirm overwrite current version」：对话框显示恢复成功，正文是「未庄的人。」，名字、别名、事实是那一行的，住处还是现在的「人物」，最上面多了「恢复前」那个点。副屏、场景自己的合成 profile，76 步全过、0 步待定。

截图（列表、预览、恢复后）只作记录，留在场景的输出目录，没进仓库。

## 对着 0.1 的真实输出重测、丢失检查（2026-11-21）

### 做了什么（大白话）

- **重测。** 上一次拿 0.1 自己的代码写出的库验导入器是 11-08（`m10-m4-import.json`），那时导入目标还是旧格式；之后目标换过几次（v3、v4、格式 5、11-18 的 RI）。这次照下文「测试数据」在当前代码上重新生成库，导进格式 5，`m10-measure` 不带 `--write` 跑（测量证据只在里程碑提交，这次没写）。原来五份库照旧全过。
- **库加宽了。** 新加三份，更像作者真用过的库（见下）。
- **加了丢失检查**（`verify::check_catalog`）：0.1 里导入器说要带过来的每一行，要么在新库里找得到，要么回执里写了为什么没带；两样都没有，就报出表名、书和 id，测量当场失败。测量程序和导入器自己的测试都接上了。
- **查出两处真问题，都修了**：作者删过一章或一个要素、上面还有批注，整个库导不进来；删掉的章的故事线丢了。另外补了测量自己的三个漏洞（见「修了的」）。

### 新加的测试库

都由 `m10-fixtures.test.ts` 生成，全是合成数据。

- **`sample-wide`**：在样书上，尽量走 0.1 自己的写入路径：
  - 帮手的写入工具（`executeOfflineWorkspaceTool`）：带角色的新关系类型和关系、章和要素上的批注和待办、一篇带格式表格（格子里有加粗、斜体、高亮）和清单的笔记、一条 Project Memory。这些调用本身也留下了一段帮手对话（会话、轮次、工具调用）。
  - 作者在 App 里删除（`deleteNode` / `deleteElement` 走回收站的那条路：删关系、标删除）：删一章（上面有批注、原来有关系）、删一个要素（上面有待办）。帮手的删除工具在有批注或关系时会拒绝，所以不用它。
  - 素材库自己的提交（`commitSampleMaterials`）：一个 PDF、一张 AVIF、一张 HEIC（字节是合成的，文件头能让 0.1 认出格式，不是真图片）。
  - Markdown 文件夹的台账（`createMarkdownMirrorRepository().record`）、帮手的工作记忆（`saveAgentWorkingMemoryInDatabase`）。
  - 0.1 没有现成写入函数可调的，照 0.1 写出的行的样子用 SQL 写：两条待办的优先级（高、低）、一条带格式的批注正文（加粗加列表）、端点是 PDF、图片、待办的内置关联、两台设备的写作日（设备键照 `device-key.ts` 算）。
  - 14 篇正文各 3 行历史快照（用 0.1 的快照服务拍），再把 42 行的预览清空，当成拍的时候没渲染出来。
  - 最后像作者退出 App 那样跑两次真实交接：第一次补上 32 行预览（交接每次只补 32 行），第二次补上剩下的 10 行。删掉的那章交接改不了缓存（0.1 不许写回收站里的章），所以没盖章；它从创建后没改过，导入照样证明它是最新的。
- **`sample-wide-one-pass`**：同一份库只跑了一次交接，还有 10 行历史没有预览。清单里写着它必须被拒：导入前的检查只报这 10 行 `history-preview-missing`，别的什么都不报，测量核对正好是这 10 行。
- **`accounts/`**：照 0.1 登记表摆的数据目录：`libraries.json`（照 `library_registry.rs` 的格式：`legacy` 认领为本机，另一个是账号库，id 是账号 subject 的 SHA-256 前 16 字节）、本机库（`lite` 的拷贝）在根上、账号库（`sample-wide` 的拷贝）在 `libraries/account-<hex>/`。测量核对 `locate::discover` 读出的主人和数据库路径，`locate::resolve` 选的是本机库、账号库留着不动，两个库各导一遍。

没有真照片也做得出 AVIF 和 HEIC：0.1 的资源管线只按文件头认格式，不解码。导入照字节复制，`display` / `thumbnail` 照旧不搬（见「资源文件」）。

### 数字

M3 Pro，release；机器同时在跑别的构建（最后一次跑时一分钟负载 28–49），时间只能参考，不和 11-08 比。

| | 样书 | 用旧 | 交接过 | 加宽（两次交接） | 加宽（一次交接） | 轻量 | 重型 | 数据目录·本机 | 数据目录·账号 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 书 / 正文 | 2 / 156 | 2 / 156 | 2 / 156 | 2 / 157 | 拒绝导入 | 1 / 80 | 1 / 679 | 1 / 80 | 2 / 157 |
| 闸门 | 通过 | 拦住 7 篇，正是生成时落后的 7 篇 | 通过 | 通过 | — | 通过 | 通过 | 通过 | 通过 |
| 和 Yjs 真值一致 | 152 / 152 | 146 / 153 | 153 / 153 | 153 / 153 | — | 68 / 68 | 619 / 619 | 68 / 68 | 153 / 153 |
| 判为最新、其实不同 | 0 | 0 | 0 | 0 | — | 0 | 0 | 0 | 0 |
| 比过的人物链接 / 表格格子 | 3 857 / 0 | 3 857 / 0 | 3 857 / 0 | 3 857 / 9 | — | 0 / 0 | 0 / 0 | 0 / 0 | 3 857 / 9 |
| 历史快照行 → 历史点 | 0 | 6 / 6 | 6 / 6 | 42 / 42 | 10 行没预览，拒绝 | 0 | 0 | 0 | 42 / 42 |
| 历史快照行 → 条目快照点（同日补；只在加宽库上跑过，用导入加逐个恢复，没跑 `m10-measure`） | — | — | — | 42 / 42，42 个都能恢复 | — | — | — | — | — |
| 丢失检查：0.1 行 / 带过来 / 回执记了不带 / 没交代 | 790 / 740 / 50 / **0** | 796 / 746 / 50 / **0** | 797 / 747 / 50 / **0** | 889 / 834 / 55 / **0** | — | 915 / 903 / 12 / **0** | 13 942 / 13 900 / 42 / **0** | 915 / 903 / 12 / **0** | 889 / 834 / 55 / **0** |
| 资源文件 | 7 | 7 | 7 | 10（含 PDF、AVIF、HEIC） | — | 6 | 6 | 6 | 10 |
| 整库导入耗时 | 3.5 s | 4.1 s | 3.7 s | 8.3 s | — | 1.6 s | 16.1 s | 2.4 s | 12.5 s |
| 峰值内存 | 49 MB | 50 MB | 49 MB | 54 MB | — | 44 MB | 182 MB | 41 MB | 55 MB |

存得一致、往返一致、锚点全成光标、历史元数据在各自的点上成立、索引不落后、字数和 dr-index 一致、五类正文的搜索探针都搜得到：九份里能导的八份全部成立。「回执记了不带」里大多是关系类型的端点种类（格式 5 没有这一项，原值在回执里），其余见下文「有意不带的」。

### 修了的

| # | 问题 | 怎么修 | 测试 |
| --- | --- | --- | --- |
| 1 | **删过一章或一个要素、上面还有批注，整个库导不进来。** 0.1 把章、要素放进最近删除时，批注留着。导入前的检查把「目标在回收站里」和「目标根本不在」当成一回事（`comment-target-missing-or-trashed`），整库拒绝。格式 5 自己删条目时批注也留着，恢复时跟着回来。 | 只有目标在 0.1 里根本没有这一行才拒绝（改名 `comment-target-missing`，`v3.rs`）；回收站里的照常导入，批注挂在回收站里的条目上 | `tests/catalog.rs` 的 `comments_and_storylines_of_deleted_chapters_and_elements_come_over`；`v3_import.rs` 里原来的悬空批注用例照旧拒绝 |
| 2 | **删掉的章的故事线丢了。** 0.1 删章时故事线的归属留着，恢复后章回到故事线里；导入只给没删的章写归属，恢复以后章不在任何故事线上（主故事线倒是写了）。丢失检查报出了 `node_storyline_link`。 | 回收站里的章、构想照样写归属（`dr-samples/src/v3/catalog.rs`），读的时候照格式 5 的规矩不算（`V3-MEMBERSHIP-RULES`），恢复时回来，和格式 5 自己的回收站一样；导入自己的格式检查跟着放行这种归属 | 同上（存着两条归属、读出来没有、主故事线还在） |
| 3 | 测量：和 Yjs 真值比较时，格式 5 的人物链接、表格格子里的字和格式都没比（只比了有没有嵌入）。换到 `plan_v3` 以后这两项挪到了别的字段，比较没跟上。 | `check_truth` 比链接（目标、种类、模块，不比改指过的块）、整个嵌入、每个格子的字、格式和链接；结果里多了比过多少条链接、多少个格子 | 测量当场断言（3 857 条链接、9 个格子，全部一致） |
| 4 | 测量：格式 5 里每篇正文都是 `body:` 文档，「每类正文一个搜索探针」按新 id 分类，五类并成了一类。 | 按 0.1 的文档种类分 | 测量：五类各一个探针，都搜得到 |
| 5 | 测量：文档说闸门拦下的正好是那几篇，测量没核对；被拒的库、数据目录里的登记表也没人核对。 | 测量核对：闸门怀疑的正文等于生成器留在 Yjs 后面的那些；清单写了必须拒的，拒绝理由必须一条不多一条不少；登记表照生成的样子读出 | 测量当场断言 |

回执多记了三样，丢失检查才能点名（导入的东西没变）：没复制成功的资源文件的 id（`assetFilesMissing` / `assetFilesMismatched`，原来只有个数）、同字节合并掉的资源（`mergedAssets`，原来不记）。

### 有意不带的（有出处，丢失检查算「回执记了」）

- 批注和待办的优先级：[kernel-v5 第 13 节](../kernel-v5.md#13-导入-01-的映射)（回执 `comment-priority-dropped`）。
- 幕（2026-12-28 起导入报告里说）：0.1 的幕成了时间线刻度上的钉，每一幕记一条 `act-became-pin`；为了不叠在一起而沿刻度挪开的章，每一章记一条 `timeline-opened`。
- 内置的「关联」类型本身、一头是图片／PDF／批注／待办／补丁的关系：[kernel-v5 第 19 节「导入 0.1」](../kernel-v5.md#导入-01)（原值在 `import_original` 的 `relations / dropped`）。
- 关系类型的角色名、颜色、端点种类：同上，只进回执。
- 批注正文的格式（加粗、列表）：批注正文是纯文字加链接（上文「待协调」4，kernel-v5 第 19 节），原 JSON 在 `import_original`，回执 `comment-body-formatting-kept-as-text`。
- 表格的表头：2026-12-17 作者定，第一行全是表头格的表格，导成带表头行的表格（`header_row`），不再记 `table-header-cell`；别处的表头格（第一行只有一部分是表头格、或在第一行以外）仍按普通格，每格记一次 `table-header-cell`（原来是每个段落一次）。格子里的格式现在保留。
- 0.1 Copilot 的采纳／拒绝动作：上文「书目文档：逐表怎么落」。
- ~~还有历史快照没有预览就整库拒绝~~：同日改成跳过并记下，见下一节「旧库里新版不能照原样收下的：默认处理」。

### 还剩的（要作者或别的会话定）

- ~~**删过分类、分类里还有要素的库导不进来**~~（同日已改：放进「未分类」，见下一节）（探针验证过）：0.1 删分类时把里面要素的分类清空（`element-category-repo.ts` 的 `softDeleteCategory`），导入前的检查对没有分类的要素报 `element-missing-category`，整库拒绝。在 `sample-wide` 的拷贝上照这个函数的写法删掉「物件与说法」（7 个要素），`m10-import analyse` 报 7 条 `element-missing-category`（外加一条 `mapping-choice-invalid`）。这是上文「待协调」26 留着没定的「无分类的要素」。建议：照 0.1 的「未分类」，导进「要素」下面一个「未分类」层级。
- ~~**历史快照没预览的库，可能永远导不进来**~~（同日已改：跳过并记下，见下一节）（推断，来自代码）：交接每次只补 32 行，而且每次都从同一批没预览的行补起，渲染失败的不跳过；有 32 行以上永远渲染不出来时，后面的永远补不上，导入一直拒绝。这次只验了「补得上、要退出两次」那种。建议：导入把补不上预览的历史行跳过并记进回执（上文「历史快照」原来就是这么写的），而不是整库拒绝。
- ~~**删掉的章若删前改过，最后一版交接证明不了它**~~（2026-12-25 已改：交接过的库不再因它拦住，见最上面一节）（同日用 `sample-damaged` 验过：闸门只拦这一篇，「仍然导入」照缓存导入）：交接写不了回收站里的章，这一篇不盖章，闸门会把它列进「无法证明」，要作者点「仍然导入」。这次的章删前没改过，所以没触发。
- 删掉的章在时间线上的位置不带（格式 5 只给不在回收站里的条目摆位置），恢复时排到刻度末尾（推断，来自代码）。
- 丢失检查不管的：字段的值（只核对有没有、在不在回收站、主故事线、写作日字数）、正文内容（那是真值比较的事）、锚点；从正文生成的待办按「同一条目、同一种」的个数对，不按 id 对；帮手对话存档和本机表按整表行数对。
- 五份库还是每次现生成，没有钉住字节（阶段 7 的事，见下文）。

### 检查

在 `next/`：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test -p dr-import-v1 -p dr-view-import -p dr-doc -p dr-samples --locked`（314 项通过、0 失败、1 项原有忽略）、`cargo xtask check --skip audit`（`m10-m4-import.json` 照旧报「过期」，这次不重写）。仓库根：`pnpm typecheck`、`pnpm lint`（0 错误，44 条原有警告，改的文件里没有）、`pnpm ci:contract:check`、`pnpm public:check`，`m10-fixtures.test.ts` 带 `DRIFTING_M10_FIXTURE_DIR` 跑通（7 项）。`m10-measure` 九份库：契约 0 条不成立。

## 旧库里新版不能照原样收下的：默认处理（2026-11-21，替作者定的，等作者过目）

**替作者定的，等作者过目。** 作者把这件事交给了协调会话，规则是：0.1 自己能打开、能显示的东西，导入一律不因为它拒绝整个库。每一种情况都有一个默认处理：作者写的字一个不丢，挪了位置的放在看得见、找得回的地方，做了什么都记下来（回执的 `adjustments`、`import_original` 的 `adjusted:<表>`、`summary.md`；丢失检查按 id 算「回执记了」）。0.1 有自己的做法的，照 0.1 的做法。只有真读不出来、或者会把新库写坏的，才仍然拒绝（见下面「还会拒绝导入的」）。原来这些情况整库拒绝（上文「待协调」26 的「先报告再协调」），升级以后作者既回不去 0.1 修，也进不了 0.2。

### 怎么做的

- 默认处理在导入自己的暂存副本上做（`dr-import-v1/src/defaults.rs`），在闸门、预检、写书目、回放历史之前，后面每一步读到的都是同一份处理过的库。原库照旧一个字节不碰。正文缓存和 Yjs 表不动（闸门的证明要对它们算哈希）；正文要做的（去掉指不到条目的链接、把表格格子摊平成字）在规划正文时做，按正文记下来。
- 新版里要起名字的只有一处：没有分类的要素放进的层级，名字用 0.1 自己的「未分类」（`leftSidebar.uncategorized`），和「未归属」「文本素材」一样写在 `dr-samples/src/v3/names.json` 里，九种语言都有（2027-01-01 起，见本页开头）。没有新文案。（2026-12-04 起又多一处，用的是作者自己的字：没名字的立绘文件叫它的要素名，见本页开头。）
- `MappingChoices` 照旧是作者的选择、照旧优先；但下面这些情况原来就没有可选的项（`MappingChoices` 只有 `profile` 和 `auto_entity_links`），所以没有「选择盖过默认」可测。
- 0.1 的做法逐条从 0.1 源码查过（下表「0.1 怎么显示」一列，出处是 `src/renderer` 下的文件）。

### 逐条

| 代码 | 真实数据怎么来的 | 0.1 怎么显示 | 现在的默认 | 记下什么 | 测试 |
| --- | --- | --- | --- | --- | --- |
| `element-missing-category` | 0.1 删分类时把里面要素的分类清空（`element-category-repo.ts` 的 `softDeleteCategory`）；另一台设备删分类时这台的要素还挂着它的 id；外键使「分类不存在」只能是损坏 | 左栏最后一组「未分类」；挂着已删分类 id 的另成一组、组名是那个 id | 「要素」下最后一个层级「未分类」，基本要素模板；它们的键值照旧是键值 | 要素 id、原分类 id | `every_default_imports_records_and_keeps_every_body`（两例）、`an_element_whose_category_has_no_row_goes_under_uncategorized_and_is_recorded`、加宽库 `sample-damaged` |
| `chapter-without-book-order` | 0.1 没有写入路径；旧数据或导入包照搬 | 读成书序 0，同序按 id | 书序 0 | 章 id | 同上 |
| `idea-has-legacy-book-order` | 没有写入路径 | 不用（读成空） | 去掉 | 原书序 | 同上 |
| `unknown-node-kind` | 没有写入路径；导入包照搬 | 不是章就当构想 | 构想 | 原种类 | 同上 |
| `incompatible-source-node-status` | 恢复构想时期拍的快照到已转成章的节点；同步接受任何状态 | 这一种的状态列表、没有一个是选中的；内存里换成默认 | 这一种的默认状态（章「草稿」、构想「漂流」） | 原状态 | 同上 |
| `chapter-in-group-dropped` | 没有写入路径 | 不用 | 去掉 | 原分组 | 同上 |
| `idea-group-missing` | 删分组时回收站里的构想还挂着它（`useDriftGroup.ts:247`） | 构想最外层 | 构想最外层 | 原分组 | 同上 |
| `membership-target-missing` | 外键使它只能是损坏 | — | 没有地方挂，去掉 | 原归属 | 同上 |
| `membership-target-trashed`（原 `membership-target-missing-or-trashed`） | 两台设备一个删故事线、一个加归属 | 章不在任何故事线下 | 归属照留，读的时候不算，故事线恢复时回来；这一章在时间线上没有位置 | 归属 | 同上 |
| `multiple-primary-memberships` | 部分唯一索引挡着，只能是损坏 | 按故事线顺序最后一条算 | 按故事线顺序最后一条是主故事线，其余仍是故事线 | 原来的几条 | 同上 |
| `act-binding-not-an-idea` | 没有能用的写入路径；导入包照搬 | 当作没绑（提示退回「幕笔记」） | 不绑 | 原绑定 | 同上 |
| `act-without-boundary` | 旧的「书首锚点」、同步种子 | 全书第一幕 | 照原样：全书第一幕 | 幕 id | 同上 |
| `duplicate-act-boundary` | 0.1 的「打散」 | 同起点按 id，后一幕拿到章节 | 照原样 | 幕 id | 同上 |
| `pin-binding-missing-idea` | 外键清掉不存在的；绑在章上没有写入路径；绑在回收站里的构想：同步竞争 | 照显示为已绑 | 时间钉留着，不再绑 | 原绑定 | 同上 |
| `source-tree-missing-parent` | 构想分组、素材夹：两台设备同时移动或删除 | 放最外层 | 放最外层 | 原上级 | 同上 |
| `source-tree-cycle` | 同上 | 素材夹在 id 最小的那个断开；构想分组会让 0.1 递归溢出 | 在 id 最小的那个断开，放最外层 | 原上级 | 同上 |
| `unknown-category-layout`、`incomplete-category-grid-position`、`auto-category-has-grid-position` | 没有写入路径（三个字段一起写）；同步按字段合并可能拆开 | 只有「固定」且两个坐标都有才用位置，否则自动摆放 | 自动摆放，不带位置 | 原摆放和坐标 | 同上 |
| `unreadable-source-kv-projection` | 损坏或旧开发数据 | `parseKv` 读成空 | 键值行按建立先后（uuidv7 的 id）排 | 原 JSON | 同上 |
| `unreadable-source-aliases` | 损坏 | 只留字符串 | 只留字符串 | 原 JSON | 同上 |
| `ambiguous-template-field`（同名） | 分类模板编辑器允许同名字段 | 两行都显示，新建要素时都抄过去 | 0.1 列在前面的那个成字段，其余的值进回执 | 被去掉的那行 | 同上 |
| `ambiguous-template-field`（id 是 `aliases`／`summary`／`portrait`） | 0.1 不会生成，只能是别的写入方经同步 | — | 换成确定的新 id（`import-kv-<哈希>`）；0.1 里没有东西按 id 指它，值按字段名跟着走 | 原 id | 同上 |
| `duplicate-value-for-template-field` | 作者在键值编辑器里打了同名；同名模板抄进新要素 | 几行都显示 | 第一个（0.1 的顺序）进字段，其余作为条目自己的键值留下 | 留作键值的那几行 | 同上 |
| `duplicate-history-value-for-template-field` | 同上，拍快照时 | — | 每个历史点上同样的规则 | 历史行 | 同上 |
| `ambiguous-history-template-field` | 模板同名时拍的快照 | — | 每个名字只留第一个 | 原元数据 | 同上 |
| `history-preview-missing` | 拍的时候预览没渲染出来；交接每次只补 32 行 | 列出来、没有摘录、能恢复 | 跳过（没有历史点），其余照导 | 历史行 | 同上；加宽库 `sample-wide-one-pass`（42 行、一次交接、10 行跳过） |
| `history-preview-unreadable`（新） | 损坏 | — | 跳过 | 历史行 | 同上 |
| `orphan-history-source` | 0.1 彻底删除东西时留着它的历史行（`project-deletion-repo.ts:94-96`） | 只能从直接链接进去 | 跳过 | 历史行 | 同上 |
| `unreadable-history-metadata` | 已删的 Apple 前端写的另一种格式；损坏 | 恢复时元数据那一半失败 | 正文版本照留，元数据不回放 | 原元数据 | 同上 |
| `incompatible-history-node-status` | 构想时期拍的、之后转成章 | 恢复时照写 | 这一项不回放 | 原元数据 | 同上 |
| `comment-target-missing`（原 `comment-target-missing-or-trashed`） | 彻底删除章、要素、分类、故事线时批注留着（`book-node-purge.ts` 等） | 审阅栏「已删除」一组 | 照留在原目标上，显示为找不到位置 | 批注 id | 同上；`sample-damaged` |
| `invalid-or-duplicate-source-relation` | 自指：帮手的 `add_relation` 不查；一头没有：同步 | 指不到的边不画 | 自指或一头没有行：去掉；一头在回收站里：照带 | `import_original` 的 `relations / dropped`（`relation-self-end-dropped`／`relation-missing-entry-dropped`） | `relations_with_nothing_at_an_end_are_dropped_and_recorded`、`original_dangling_source_relation_is_dropped_and_recorded` |
| `writing-day-invalid` | 同步只查格式不查日历（`2026-02-31` 能过） | — | 没有地方放，去掉 | 原行 | 同上；`sample-damaged` |
| `writing-day-duplicate`（新） | `(书, 天, 设备)` 没有唯一索引 | 热力图加在一起 | 加在一起，放进 id 最小的那行 | 原字数 | 同上 |
| `plot-grid-position-key-regenerated` | 同步插行时的占位键 `pending` | 按键、再按 id 排 | 按同样的顺序生成新键 | 原键 | 同上 |
| `unreadable-source-template` | 损坏 | — | 不写成模板文档，原文留在书目上 | 原 JSON | 同上 |
| `invalid-source-entity-link`、`unsupported-entity-link-target-kind` | 粘贴可以带进任何种类、空 id | 指不到的链接变暗 | 去掉链接，字留着 | 正文 | `links_the_book_cannot_keep_and_flattened_table_cells_keep_their_text` |
| `unsupported-table-cell-mark`、`unsupported-table-cell-content` | 笔记的表格格子收 `block+`：列表、标题、代码块等，能用快捷输入或粘贴写进去 | 照显示 | 字留着，格子里的块格式和不认识的标记去掉 | 正文 | 同上 |

每一例都核对：导入不带选择就完成；每篇正文的字和 0.1 的缓存一样；回执、`import_original`、`summary.md` 都记了；丢失检查没有没交代的。

### 还会拒绝导入的

这些在普通的导入对话框里仍然会出现，样子照旧（「导入前需要映射选择」加 `代码: 来源` 的列表），没有改文案，交给作者定说法。只有 `unreadable-source-prose` 2026-12-28 起有自己的一屏：列出哪本书哪一篇读不出来，并写明用旧版的最后一版打开一次再退出（旧版启动时会把这份缓存重新写好），带下载按钮（`State::Unreadable`）。

| 代码 | 什么时候出现 | 为什么不给默认 | 测试 |
| --- | --- | --- | --- |
| `entry-id-invalid-or-colliding`、`invalid-id` | 章、构想、分类、要素、故事线、笔记等的 id 带 `/` 或 `\|`、超过 246 字节、以 `root-`／`import-` 开头，或者两行同一个 id。0.1 自己只写 uuidv7；只有别的写入方经同步（同步收任何不含控制字符、255 字节以内的 id；已删的 Apple 前端接受调用方给的 id），或者本来就撞号的导入包 | 这些 id 写在正文缓存的链接里、快照预览里、Yjs 文档 id 里、交接清单里、Markdown 文件夹台账里；改 id 就得改缓存的字节，交接的哈希证明随之失效 | `what_cannot_be_read_or_named_still_refuses`（两例） |
| `template-prose-id-not-representable` | 书的 id 带 `/` 或者太长（模板文档名是 `<书>/<模板>/<模块>`）。分类、故事线 id 太长的情况，这次改成模板 id 超过 64 字节就用哈希，能导了 | 书的 id 0.1 只写 uuidv7；同上 | 同上；`a_long_category_id_gets_a_hashed_template_and_imports` |
| `invalid-book-id` | 书的 id 为空、带控制字符或超过 256 字节：0.1 的 id 规则（255 字节以内、无控制字符）下到不了，只能是损坏 | 同上 | 同上 |
| `unreadable-source-prose` | 一篇正文的缓存不是 JSON：笔记有 `CHECK` 挡着，别的只能是损坏 | 这篇的字只在 Yjs 里，新版读不了 Yjs | 同上；`undecided_mapping_stops_before_target_or_device_writes`、开发命令行那一例 |
| `prose-not-writable`（新）、`mapping-choice-invalid`、`v3-invariant` | 新版的正文或书目写入器、或格式 5 的检查不收；现在没有已知的 0.1 数据会走到这里 | 兜底：宁可拒绝，也不写出半本书或坏掉的书。预检先在内存里把每篇正文、模板写一遍试试 | 没有能合成出来的例子，没有测试 |

### 两处顺带的

- 交接每次只补 32 行预览：现在跳过没预览的行，不再整库拒绝，所以只退出一次也能导（`sample-wide-one-pass`：42 行里 32 行成历史点，10 行跳过并记下）。
- 删前改过的章：最后一版交接写不了回收站里的章，这一篇证明不了，闸门照旧列出它（`sample-damaged`：闸门只拦这一篇），「仍然导入」照缓存导入它。（2026-12-25 起不再拦，见最上面一节。）

### 数字

`m10-measure` 不带 `--write`，十份库（原来九份加 `sample-damaged`；`sample-wide-one-pass` 原来是「必须被拒」，现在照导）。契约 0 条不成立。

| | 书 / 正文 | 闸门 | 和真值一致 | 历史行 → 点（跳过并记下） | 丢失检查：行 / 带过来 / 记了不带 / 没交代 |
| --- | ---: | --- | ---: | ---: | ---: |
| 样书 | 2 / 156 | 通过 | 152 / 152 | 0 | 790 / 740 / 50 / **0** |
| 用旧 | 2 / 156 | 拦住 7 篇 | 146 / 153 | 6 / 6 | 796 / 746 / 50 / **0** |
| 交接过 | 2 / 156 | 通过 | 153 / 153 | 6 / 6 | 797 / 747 / 50 / **0** |
| 加宽（一次交接） | 2 / 157 | 通过 | 153 / 153 | 32 / 32（10） | 889 / 824 / 65 / **0** |
| 加宽（两次交接） | 2 / 157 | 通过 | 153 / 153 | 42 / 42 | 889 / 834 / 55 / **0** |
| 损坏 | 2 / 155 | 拦住 1 篇（删前改过的章） | 150 / 151 | 0 | 798 / 746 / 52 / **0** |
| 轻量 | 1 / 80 | 通过 | 68 / 68 | 0 | 915 / 903 / 12 / **0** |
| 重型 | 1 / 679 | 通过 | 619 / 619 | 0 | 13 942 / 13 870 / 72 / **0** |
| 数据目录·本机 | 1 / 80 | 通过 | 68 / 68 | 0 | 915 / 903 / 12 / **0** |
| 数据目录·账号 | 2 / 157 | 通过 | 153 / 153 | 42 / 42 | 889 / 834 / 55 / **0** |

「判为最新、其实不同」十份都是 0。「损坏」里和真值不同的 1 篇就是闸门拦下、作者点了「仍然导入」的那一章；还有 1 篇 Yjs 文档没有对应的正文，是彻底删掉的那一章留下的。重型库「记了不带」从 42 变成 72：丢失检查原来读素材的不带记录时用错了字段名（`materialId`，回执写的是 `material_id`），同一个文件的第二个素材（名字不保留）原来算成「带过来」，现在算「记了不带」；导入本身没变，加了单元测试钉住字段名。

### 检查

在 `next/`：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo xtask check --skip audit` 通过。`cargo test`：`dr-import-v1`、`dr-view-import`、`dr-workspace` 463 项通过；`dr-agent-tools` 107 项、`dr-doc` 172 项（1 项原有忽略）、`dr-samples` 13 项通过。仓库根：`pnpm typecheck`、`pnpm lint`（0 错误，44 条原有警告）、`pnpm ci:contract:check`、`pnpm public:check`，`m10-fixtures.test.ts` 带 `DRIFTING_M10_FIXTURE_DIR` 跑通（8 项）。

改了的测试：原来断言「拒绝导入」的几例（`ambiguous_or_unsupported_sources_stop_before_v3_writes`、`malformed_source_is_reported_without_automatic_repairs`、`duplicate_historical_values_do_not_overwrite_one_structured_field`、`unsupported_prose_links_and_table_marks_remain_in_the_source_and_stop_import`、`a_long_legacy_id_is_reported_before_constructing_a_scoped_template_doc_id`、`original_dangling_source_relation_is_pending_before_any_target_or_identity_write`）照这次的规则改成断言照导、记下、字不丢、丢失检查通过，并入 `tests/defaults.rs`；要验「预检拦住时什么都不写」的几例（`undecided_mapping_stops_before_target_or_device_writes`、开发命令行一例、`dr-view-import` 的 `pending_is_prewrite_then_explicit_choices_import_into_a_new_preferred_v3_library`）换成仍会拒绝的情况（正文缓存不是 JSON、id 撞号）。
## 0.1 的设置、快捷键和工作记忆（2026-11-21）

审计发现三样东西导入时搬进了回执、却没人用，作者升级后拿到的是默认值：这台设备的设置和快捷键、账号里同步的 0.1 偏好、每本书的帮手工作记忆。这一轮把它们接上。没有新界面、没有新的界面文案；只有导入摘要 `summary.md` 末尾多一节。

### 做了什么（大白话）

1. **设置和快捷键跟过来（每台设备一次）。** 0.1 最后几版退出时，把这台设备的设置、快捷键和「主动建议」开关抄进交接清单（[docs/v2-handoff.md](../../v2-handoff.md)），导入时原样存进 `<新库>/import-v1/receipt.sqlite` 的 `local_setting`。现在导入完、新库成为打开的库的那一刻，新版把其中意思相同的设置写进自己的设置（下表），快捷键写进 `keys.bindings`，马上生效。
   - **只写新版里还没设过的键。** 作者在新版里改过的，或者偏好同步给这个键记过真正改动的（账本里时间晚于 `1970-01-01`），都不动。
   - **0.1 的默认值不带。** 0.1 把每个设置都存着，改没改过都存，所以和 0.1 默认值一样的值不算作者选的，不写，新版用自己的默认值（见下面「替作者定的」第 1 条）。
   - **超出新版范围的数照注册表的办法收进范围**（段距 0.1 最多 3em，新版 2.5em），原值和写进去的值都记下。导完的对话框里各说一句（「段间距」原来是 3，改成了 2.5）；导入的正文字体带不过来也说一句（2026-12-28）；别的只记在回执里。新版不认的值（比如不存在的主题名）不写，记下。
   - **登录着时**，带过来的设置和作者刚在这台设备上改的一样：下一轮偏好同步把其中跟账号的传进账号（谁新谁赢照旧）。
   - **一台设备只做一次。** 做过就记设备值 `import.v1_settings_adopted`（和「自己弹出」的 `import.v1_offered` 同一种做法）。导的旧库没抄到设置（没经过交接）不算做过，之后导别的库还会看。
   - **快捷键。** 新版的快捷键表本来就用 0.1 的命令 id，同一个 id 才算同一个命令（10 个）。作者在新版里改过的不动；键位换成新版的写法（`Mod+Shift+F` → `shift-secondary-f`，`Mod` 是 ⌘ / Ctrl，Mac 以外 0.1 的 Ctrl 也是主键）；和新版别的命令撞了的（查法和「设置 → 快捷键」里改键时一样：列出的、固定的、整个 App 的，编辑器里的格式键不算），这个命令留默认，并记下撞了谁；两个命令在 0.1 里互换了键位的，照样互换。新版没有的命令（`saveCurrentEditor`、`closeProject`）、新版认不出的键位（比如要按 Shift 才打得出的符号，跟键盘布局有关）记下不带。和改键一样，带过来的键位替换这个命令的全部默认键位（`prevTab` / `nextTab` 默认各有两个）。
2. **账号里的 0.1 偏好（登录时）。** 0.1 用自己的键名把一组偏好同步进账号（`preference-fields.ts`：`themeMode`、`bodyFontSize`、`shortcutBindings`…），新版用自己的键名同步进同一个袋子。现在新版同步时，某个新键在账号里还没有真正的改动（没有，或者只有某台设备补上的「没改过」默认值，时间是 `1970-01-01`），就看袋子里对应的 0.1 键：它有真正的改动时间，就把它（按同一张表换算、收进范围）当作这个新键的账号值，照 M37 的规则合并——谁新谁赢，本机更晚、还没传上去的改动照样赢；它赢了就写进新键，别的设备以后直接从新键拿。**0.1 的键一个字节都不改、不删**：另一台设备上的 0.1 可能还在用。只在本机的设置（界面字号、故障报告）两边都不同步，不参与。
3. **工作记忆（导入时）。** 0.1 每本书的帮手工作记忆在 `receipt.sqlite` 的 `local_agent_working_memory`；新版的工作记忆是另一处（M30，`dr_agent::memory`，[m30-long-tasks-memory.md](m30-long-tasks-memory.md)）。现在导入一写完（还在导入的后台线程里、换库之前），每本书的旧工作记忆就写成这本书的工作记忆——前提是新版这本书的工作记忆是空的；不是空的就不动。0.1 里删掉的、只有空白的不算（和 0.1 自己判断「有没有」一样）。续导时以前带过来的不再带。没有界面。

### 对照表

范围写「账号」的是跟账号同步的设置（两边都同步），「本机」的两边都只在这台设备。

| 0.1 键 | 新键 | 换算 |
| --- | --- | --- |
| `settings-storage.themeMode` | `appearance.theme`（账号） | `light` / `dark` / `system` 原样。0.1 默认浅色，新版默认跟随系统 |
| `settings-storage.interfaceTextSize` | `appearance.interface_text_size`（本机） | 同名，0.1 的「最小」读成一样大的「较小」；0.1 存储版本低于 35 的先照 0.1 自己的改名换算（`standard`→`small`、`large`→`standard`） |
| `settings-storage.uiLocale` | `language.ui_locale`（账号） | 九种语言同一个码；和这台电脑的系统语言一样的不算选择（新版默认就跟系统） |
| `settings-storage.bodyFontSize` | `editor.font_size`（账号） | px，两边都是 12–28 |
| `settings-storage.lineHeight` | `editor.line_height`（账号） | 两边都是 1.0–2.0 |
| `settings-storage.paragraphSpacing` | `editor.paragraph_spacing`（账号） | em；0.1 是 0–3，新版 0–2.5，超出的收进 |
| `settings-storage.maxLineWidth` | `editor.page_width`（账号） | px，两边都是 480–1280 |
| `settings-storage.paragraphIndent` | `editor.paragraph_indent`（账号） | `none` / `one` / `two` 原样 |
| `settings-storage.autoImmersiveWriting` | `editor.auto_immersive`（账号） | 开关 |
| `settings-storage.typewriterMode` | `editor.typewriter_mode`（账号） | 开关 |
| `settings-storage.typewriterPosition` | `editor.typewriter_position`（账号） | %，两边都是 25–75 |
| `settings-storage.autoElementLinkEnabled` | `editor.auto_entity_links`（账号） | 开关（同一句「自动要素链接」） |
| `settings-storage.agentTurnIterationLimit` | `agent.max_model_rounds`（账号） | 正整数；`null` 两边都是不限 |
| `settings-storage.sendCrashLogs` | `privacy.crash_reports`（本机） | 开关 |
| `project-checkin.enabled` | `agent.proactive_suggestions`（本机） | 开关（「主动建议」） |
| `settings-storage.accentColor` | `appearance.accent_color`（账号） | 取值原样；新版不认的记下不带（下面几行同） |
| `settings-storage.agentEditRevealAnimation` | `appearance.agent_edit_reveal_animation`（账号） | 开关 |
| `settings-storage.editorFontSource` | `editor.font_source`（本机） | 2026-12-17 作者定：`system-serif` / `system-sans` / `system-mono` 原样；`system-custom`（0.1 的「自定字体」）换成新版的 `system`，字体名由下一行带过来，名字是空的就留默认、记下原因；`imported`（0.1 导入的字体文件）留默认、回执里写原因：0.1 把那个字体文件存在 WebView 的 IndexedDB 里（macOS 是 WebKit 自己的记录格式，Windows 是 Chromium 的 LevelDB），新版读不可靠 |
| `settings-storage.editorSystemFontFamily` | `editor.font_family`（本机） | 字体名原样 |
| `settings-storage.editorTextWrap` | `editor.text_wrap`（本机） | 取值原样 |
| `settings-storage.editorIndentStep` | `editor.tab_indent_width`（账号） | 取值原样，超出范围的收进 |
| `settings-storage.caretColor` | `editor.caret_color`（账号） | 取值原样 |
| `settings-storage.commentMarksVisible` | `editor.comment_marks_visible`（账号） | 开关 |
| `settings-storage.entityLinkInteractive`、`entityLinkColorMode`、`entityLinkHighlightMode`、`entityLinkBandStyle`、`entityLinkKindColors` | `editor.entity_link_interactive`、`editor.entity_link_color_mode`、`editor.entity_link_highlight_mode`、`editor.entity_link_band_style`、`editor.entity_link_kind_colors`（账号） | 取值原样 |
| `settings-storage.outlineRailMode` | 设备值 `workspace.outline_hidden_by_default`（本机） | 2026-12-17 作者定：`hidden` 记成「大纲默认收起」，还没存过布局的书打开时大纲是收起的（存过布局的书照它自己的）；`visible` / `always` / `auto` 和新版默认一样，不写 |
| `shortcuts-storage.bindings.<id>`，账号里是 `shortcutBindings` | `keys.bindings.<同一 id>`（账号） | `closeActiveTab`、`findInEditor`、`globalSearch`、`goBack`、`goForward`、`prevTab`、`nextTab`、`toggleBottomTimeline`、`toggleImmersiveWriting`、`newEntity`；只带和 0.1 默认不一样、也和新版默认不一样的 |

没有对应、不带的（0.1 的值不是 0.1 默认时，回执和摘要里记下）：

| 0.1 键 | 为什么 |
| --- | --- |
| `recentEntitiesLimit` | 新版没有最近列表长度 |
| `editorUndoDepth` | 新版没有撤销步数设置 |
| `autoSnapshot` | 新版历史一直记（M09），没有开关 |
| `agentAuth` | 0.1 已退役的凭据记号 |
| `agentProvider`、`agentModel` | 新版有意思一样的 `agent.provider`、`agent.model`，但不直接写：新版的模型路线由模型连接来定，先查服务商连没连上，再给模型配一个它支持的思考档；直接写进去，模型不支持现在的思考档时帮手发不出去（`ModelInfo::run_config` 会拒绝）。作者在「设置 → Agent」重选一次 |
| `agentEffort`、`agentThinking` | 0.1 是「推理强度」和「思考开关」两个值，新版 `agent.thinking` 是一个档位，可选的档随模型变，没有一对一 |
| `agentToolSearch` | 新版没有工具搜索开关 |
| `lastAgentConvByProject` | 旧对话只读搬过来，没有能接着开的对话 |
| `agentOnboardingStep`、`guidesSeen` | 这是这台设备看过哪些引导，不是设置（新版有自己的设备值 `agent.onboarding`、`guides.seen`），见「替作者定的」第 3 条 |
| 快捷键 `saveCurrentEditor` | 新版不用手动保存 |
| 快捷键 `closeProject` | 2026-11-14 去掉了 |

新版独有、0.1 没有的：`editor.justify`、`appearance.reduce_motion`、`appearance.interface_density`、`agent.thinking`（见上）、快捷键 `focusLeftSidebar`。交接里还有书架封面画风、导出对话框记的名字和选项、各书布局等，不是注册表里的设置，这一轮没带（见「没做的」）。

表在代码里是 `next/crates/dr-shell/src/settings/v1.rs` 的 `FIELDS`、`NO_EQUIVALENT`、`SHORTCUTS`，字体来源的换算在 `font_source`，大纲收起在 `outline_rail`；测试 `every_field_of_the_01_state_is_mapped_or_has_a_reason` 钉住 0.1 `settings-store.ts` 的 40 个字段每个要么有对应、要么有原因，`the_01_font_sources_and_the_hidden_outline_come_over` 钉住上面两条 2026-12-17 的规则，`dr-shell/tests/ui_polish.rs` 的 `a_book_without_a_layout_opens_with_the_outline_the_01_switch_hid` 钉住没存过布局的书打开时大纲收起、存过的照自己的。

### 什么时候、在哪里做

| 什么 | 什么时候 | 在哪里 |
| --- | --- | --- |
| 设置和快捷键 | 导入完、换库成功的那一刻（`replace_with_commit` 的回调里，`follow_library_registry` 之后），每台设备一次 | `dr-view-import/src/carry.rs` 的 `adopt_settings`：读 `dr_import_v1::carry::captured_settings`，按 `dr_shell::settings::v1::adopt` 写进设置文件，重绑快捷键 |
| 工作记忆 | 导入写完、建摘要之前，导入的后台线程里 | `dr_import_v1::carry::carry_working_memory`，经 `dr_agent::memory::replace`（按版本号比较写入，不会盖掉别人刚写的） |
| 账号里的 0.1 偏好 | 每一轮偏好同步；只对还没有真正改动的新键起作用 | `dr-account` 的 `sync_preferences_with_client_adopting`，`dr-view-account` 传 `adopt_from_v1` |

**为什么放在偏好同步的合并里，而不是「第一次同步时做一次」。** M37 的合并本来就是一个键一个键地比时间、谁新谁赢；把 0.1 键当成这个新键的另一个候选值，「谁新谁赢」「不盖新版已有的改动」就是同一次比较，不用另立规则。它不靠这台设备记什么，所以晚登录的设备、上次同步半路断了的设备都对；每台设备看同一个袋子，算出同一个结果。新键一旦有了真正的改动（带过来以后马上写进新键），以后就不再看 0.1 键，所以它实际上只发生一次。做成「第一次同步做一次」要另记一个设备值，而且第一次同步失败、或者别的设备先补了默认值时都会出错。

### 记在哪里

- `receipt.sqlite` 新表 `carried`，每个 0.1 值一行：种类（`setting` / `shortcut` / `working-memory`）、0.1 键、新键、去向、原值、写进去的值、原因、书名。去向：`adopted`（带了）、`clamped`（收进范围后带了）、`kept-here`（新版已有，没动）、`default`（0.1 默认，没什么可带）、`no-equivalent`、`invalid`、`conflict`；工作记忆是 `adopted` / `kept-here` / `not-carried`。
- `summary.md` 末尾一节「设置、快捷键和工作记忆」，按去向一行一类列出；0.1 默认值不列（没丢东西）。续导会重写摘要，下一次记录时这一节照表补回。
- 偏好同步带进来的不进回执（那不是导入，也可能根本没导入过）；带过来以后它就在账号的新键里。

### 顺手修的两处

- **偏好同步把「不限」丢了。** M37 收到 `null` 一律当「回到默认」，`agent.max_model_rounds` 的 `null`（不限）到了另一台设备变成 50。现在只有不接受 `null` 的键（界面语言：`null` 是跟系统）才回到默认（`dr-view-account` 的 `apply_synced_preference`）。
- **帮手的模型连接不跟设置。** 它启动时把迭代上限读进内存，之后偏好同步或导入改了设置它不知道，作者下次换模型时又把旧值写回去。现在设置一变它就跟上迭代上限（`dr-view-agent` 的 `Connections::follow_settings`）；模型路线仍由它自己检查后定。

### 替作者定的

1. **和 0.1 默认值一样的值不带**（推荐保持）。理由：0.1 存的是全部值，分不出哪些是作者选的；把默认值也写进新版，会让它们都变成「作者设过的」，以后跟不上新版默认，登录时还会当成这台设备的新改动传进账号、盖掉别的设备。后果：主题 0.1 默认浅色、新版默认跟随系统，所以 0.1 里没碰过主题的作者升级后跟随系统（系统是深色就变深色）；0.1 里明确选过「浅色」的作者和没选过的分不出来，也跟随系统。要改成「浅色也带」只改对照表一处。
2. **模型服务商和模型、思考和推理强度不带**（推荐保持）。理由见对照表：直接写会绕过模型连接的检查，可能让帮手发不出去。作者在「设置 → Agent」重选一次。
3. **看过哪些引导不带**（`agentOnboardingStep`、`guidesSeen`）。它们不是设置；新版的引导介绍的是新界面。
4. **账号里的 0.1 偏好只在新键还没有真正改动时才看**，带过来一次以后不再跟着 0.1 走；之后另一台设备在 0.1 里改的，新版不再跟（反过来新版改的，0.1 也看不到，两边键名不同）。
5. **快捷键撞了留默认，不替作者挑谁让**；被撞的是新版固定的键（比如 ⌘, 是设置）时只能这样。
6. **回收站里的书的工作记忆带不过来**：M30 不许往回收站里的书写工作记忆，记为 `not-carried`（原因写在回执里）。
7. **一台设备只做一次，没抄到设置的导入不算做过**。

### 测试

| 测试 | 证明 |
| --- | --- |
| `dr-shell` `settings::v1::tests`（8 条） | 0.1 的 40 个设置字段每个都在表里；每个有对应的设置照值写进；0.1 默认、新版已设、偏好同步记过改动的不写；超出范围收进并记原值；新版不认的值不写；存储版本 35 前后的界面字号；键位换算（Mac 与 Windows 的 Ctrl、`{`、功能键、单键不收）；快捷键互换、撞了新版的 ⌘,、新版已改、命令不存在、键位认不出；账号里的 0.1 值换算 |
| `dr-import-v1` `tests/carry.rs`（4 条） | 合成 0.1 库（加了交接抄下的设置、快捷键、主动建议开关和一本书的工作记忆）导入后：读回抄下的设置；工作记忆带过来，在新版里改过以后再带一次不动、记录还是「带了」；新版已有的不覆盖；删掉的、空白的不算，别的库的书记为没带过来；摘要那一节只有一份 |
| `dr-view-import` `tests/carry.rs`（2 条） | GPUI 测试平台上从对话框导入：每个有对应的设置都换上了，段距收进 2.5，新版已设的字号、偏好同步记过的行距没动，服务商没动；快捷键互换、新键位带了，撞 ⌘, 的没带；设备值记下；书的工作记忆在新库里；回执和摘要逐条记着，包括没带的；再做一次什么都不变。没抄到设置的旧库什么都不带、不记设备值 |
| `dr-account` `another_clients_value_stands_in_for_a_key_without_a_change_and_is_left_alone` | 假服务上，别的客户端的值只顶替没有真正改动的键，本机更晚的改动赢，新版已有的改动不被替，它自己没改过的默认值不算，0.1 的条目逐字节不变；带过来一次以后它再改也不跟 |
| `dr-view-account` `the_01_clients_synced_preferences_are_adopted_and_left_in_the_bag` | 假服务上一袋 0.1 客户端写的真实键名：主题、字号、行距、缩进、段距（收进 2.5）、页宽、打字机、语言、不限迭代、快捷键照规则带过来；本机更晚的字号、新版别的设备选过的行距赢；0.1 没改过的不算；⌘, 撞了不带；每个 0.1 条目逐字节不变、一个不少；第二台设备从新键拿到；0.1 之后再改不跟 |
| `dr-view-agent` `a_round_limit_written_into_the_settings_is_followed` | 设置里改了迭代上限（80、不限），模型连接跟上；它自己再保存时写的是它跟上的值 |

### 没做的

- 交接里还有但不是注册表设置的：书架封面画风（`shelf:cover-style`，新版是设备值 `shelf.cover_style`）、导出对话框记的作者名和选项（`drifting.manuscriptExport.v1`）、各书的布局和视图模式（`ui-storage` 等）、看过的 Markdown 文件夹引导。没对过两边的值，这一轮不带。
- 回收站里的书的工作记忆（见上第 6 条）。
- 真窗口（调试桥）和真实 Hosted 上没验；正式身份的包从 0.1 升级的那一次也没验。

## 第一次打开时自己弹出（2026-11-20）

作者 2026-11-20 定：老用户升级后第一次打开新版，找到旧书库就自动弹出现有的导入对话框，不加新界面、不加新文案。在这之前，升级的人打开新版看到的是空的「全部项目」，入口只在左栏。

### 做了什么（大白话）

- **什么时候弹。** 窗口一开就是「全部项目」、上面没有首次引导压着的时候：首次引导刚走完的那一下，或者这台设备早就看过首次引导、这次打开直接是「全部项目」。一开就回到上次那本书的不弹。
- **弹什么。** 就是点左栏「导入 · Drifting 0.1」时的那个列表（每个本机旧库一行、「选择文件夹」「取消」）。本机没找到旧库就什么都不弹，绝不自己弹系统的选文件夹面板。
- **只弹一次。** 这台设备上这个对话框显示过（自己弹的，或者作者从左栏点开的），就记下来（设备值 `import.v1_offered`），以后不再自己弹。入口还在左栏。
- **没登录**：找到本机旧库就弹。只找到账号的旧库时不弹，铃铛里说一句（见下面「自己不会跟过来的书」）。
- **登录着**：只有这次导入会被放行时才弹，免得弹出来又拒绝。也就是账号书库在本机是空的（新账号里没动过的、正在写的样书不算，[m24-sea.md](m24-sea.md)「账号书库里的样书」），并且先问过服务端、这个账号在新格式里什么都没有（和导入自己用的是同一问，`AccountCheck::ask`）。
  - 服务端问不到（断网、会话过期、服务端出错），或者说账号已经有书：不弹，也不记「弹过」，下次打开再问。
  - 启动时会话还在核对，就等它核对完再问，最多等 20 秒。
  - 本机的账号书库已经有书：不问服务端，不弹。
- **换了书库以后**（刚登录、启动时会话核对完才换到账号的书库）再看一次；正在换的时候不弹。
- **开发版**照旧不看正式版的文件夹，所以不会自己弹；设了 `DRIFTING_APP_DATA_DIR` 才会（测试和调试桥验收）。

自己弹只是把对话框打开：什么都不写，不建目录，不碰 `libraries.json`，不往服务端传东西。

### 自己不会跟过来的书（2026-12-28）

有几种情况书都还在，只是不会自己出现在书架上，以前哪儿都不说。现在铃铛里各说一句（`dr-view-import/src/notices.rs`，时机和自己弹出一样：窗口一开就是「全部项目」、换完书库以后）：

| 什么时候 | 键 `import.v1.notice.*` | 说几次 |
| --- | --- | --- |
| 没登录，0.1 的书都在账号的旧库里，本机书库里还没有作者自己的书 | `sign_in`，带「登录」 | 每次启动，登录以后撤掉 |
| 登录前在本机书库里写过项目，登录后换成了账号的书库 | `kept_local` | 每次登录 |
| 账号在本机和服务端的新格式里都是空的，0.1 的云端里还有东西（`GET /usage` 的 `namespaces.project-v1.usedBytes`），这台设备上又没有这个账号的旧库 | `in_old_cloud` | 每次启动，直到书架上有书 |
| 这台设备上有这个账号自己的旧库，没导入过，账号又已经有书，导不进来了 | `left_behind` | 一台设备一次（设备值 `import.v1_left_behind`） |

- 没登录时从左栏点「导入」，列表里本机旧库后面也列出账号的旧库，上面写着登录就能导进账号，旁边有「登录」。直接点那一行照旧导进本机书库（上面最后一种情况的出路要走这里）。
- 没登录时看过这个列表，`import.v1_offered` 记的是 `"signed-out"`：登录以后还会自己弹一次。

### 怎么接的

- 外壳多一个钩子 `dr_shell::pages::after_first_run`：窗口先显示「全部项目」、上面没有首次引导时调用（首次引导结束的那一下；设备看过首次引导、或者根本没登记首次引导时，窗口建好以后）。
- `dr_view_import::init` 登记这个钩子，调 `LegacyImport::offer`。条件都满足时它走的就是书架入口那条 `choose`，所以列表、认账号库、后面的检查和拒绝都是同一套。
- 对话框一显示就写设备值（`dr-view-import/src/lib.rs` 里盯着导入状态的那个观察者），所以从左栏点开也算。

### 测试

| 测试 | 说明 |
| --- | --- |
| `the_first_bookshelf_offers_the_import_by_itself_once_on_a_device`（`tests/import.rs`） | 本机书库、合成的 0.1 文件夹：窗口一开列表就在，没弹系统面板，设备值写了；关掉以后本窗口和新开的窗口都不再弹，书库里什么都没多 |
| `without_0_1_libraries_nothing_offers_itself`（同上） | 0.1 文件夹不存在、存在但没有库：都不弹、不弹系统面板、不写设备值；从书架入口点开过一次以后，新窗口不再自己弹 |
| `signed_in_the_import_offers_itself_once_the_server_says_the_account_has_nothing`（`tests/account.rs`） | 登录着、假服务端断线：不弹、不写设备值；会话还在核对：先不弹，核对完、服务端说是空的才弹，最前面是这个账号自己的 0.1 库；弹出来以后数据目录、登记表、服务端都没变 |
| `signed_in_the_import_does_not_offer_itself_to_an_account_that_has_books`（同上） | 别的设备已经往账号里放了书：只在服务端有时不弹；同步到本机以后不问服务端（服务端断着线）也不弹 |
| `signed_out_an_accounts_01_library_is_said_to_need_signing_in`（同上） | 没登录、只有账号的旧库：不弹，铃铛里一句带「登录」；从左栏点开是列表不是系统面板；手选那个文件夹也是同样的话和按钮；登录以后导入照样自己弹，那句话撤掉 |
| `an_empty_account_with_books_in_the_old_cloud_is_told_where_they_are`（同上） | 0.1 的云端是空的不说，有东西就说一次 |
| `a_01_library_the_account_can_no_longer_take_is_said_once`（同上） | 账号已有书、本机有它的旧库：说一次，以后新开窗口不再说 |
| `the_import_offers_itself_once_the_accounts_library_took_over`（同上） | 窗口开着本机书库、随后才换到账号书库（2026-12-28 前这一次不弹，要等下次打开） |
| `signing_in_says_where_the_books_made_before_it_are`（同上） | 本机书库里有书，登录换成账号书库：说一次 |

真窗口：场景 `next/crates/dr-cli/scenarios/import-offer.json`（合成的 0.1 库、场景自己的本机书库）。第一次启动没按任何东西，等到导入列表自己出现，截图，Esc 关掉；退出再启动，「全部项目」上没有对话框。`switch-v3.json` 的两次启动加了设备值 `import.v1_offered`（它也把 `DRIFTING_APP_DATA_DIR` 指到合成库，但要测的是别的）。

### 没验的

- 正式身份的包上从 0.1 升级后第一次打开（要在不是日常用的账户或虚拟机里做，[release-handover.md](../release-handover.md) 第 8 步）。
- 真实 Hosted 上登录着的那条路：只对本机假服务验过。

## 登录状态下导入（2026-11-20）

### 做了什么（大白话）

1. **登录了 Hosted 账号时，「导入 Drifting 0.1」导进这个账号自己的书库。** 和没登录时一样，先写进数据目录里一个新的 `reimport-v5-<uuid>/`，全部导完、索引建好才换过去。换的时候 `libraries.json` 里这个账号那一行改指新目录：id 还是 `account-<哈希>`，owner 还是这个账号；原来那个空的账号书库目录留在磁盘上，不再登记（`dr_account::LibraryRegistry::adopt_for_account`）。换完，账号状态跟着改（`dr_view_account::follow_library_registry`），同步监督看到打开的正是账号书库，就照常连上，把整个库传上去。
2. **只在这个账号在新格式这边什么都没有时才导。** 这就是「一个账号只由一台设备导入」（「待协调」第 8 条）。
   - 本机：打开着的账号书库里一篇文档都没有。回收站里的书、只在这台设备上的书都算有。选了旧库就查，有就当场拒绝。
   - 服务端：开始写之前问一次这个账号的 `loro-v2` 里有没有记录（`dr_sync::SyncHttpClient::stream_is_empty`）。服务端一直留着删除记录，所以只要传过东西就不会再是空的。有记录就拒绝。问不到也拒绝，不猜：断网、服务端出错、登录过期，或者这台设备上没有这个账号的会话。
   - 导完、换库之前用新书库去占这个账号：第一批只在账号还空着时才收（`SyncEngine::claim_account`，[m36](m36-sync-v2.md#登录状态下导入-01)）。占到以后不再看本机书库空不空（2026-12-28 改）：开着的账号书库这时同步下来的，就是刚传上去的这一批，只是还没有图片附件；导入期间作者在里面写的、还没传上去的，换库时带进新书库（`open_target` 的 `bring_unsynced`，连附件）。没占到就留着导好的目录不换、不登记，照样拒绝。两台设备同时导，只有一台成。
   - 一开始就被拒时什么都不写：不建目录，不写清单和续导指针，不碰 `libraries.json`，不认领旧版的安装身份，也不往服务端传东西。
   - 第一台导完、同步上去以后，别的设备登录同一个账号，靠同步拿到全部书。它们再导，本机或服务端已经有东西，被拒。
3. **没登录时导进一个新的本机书库**，登记成 `Local`。原来那个本机书库里作者自己的书会跟过来，已经有的书不再导，见下面「本机原来的书和重复导入」。登录不会把本机书库的书带进账号书库；退出登录回到本机书库，账号书库还是导进来的那个。
4. **导入期间同步碰不到半成品。** 导入写的是一个没登记的新目录，同步只跟着打开着的书库走。换库时同步先暂停、排空；新库打开以后，要等账号状态跟上才连，所以第一次上传的就是导完的整库。导入被打断（退出 App、取消、崩溃）或者失败时，账号书库原样不动。续导指针按书库分开：本机书库的还是 `reimport-v5-pending.json`，账号书库的是 `reimport-v5-pending-<登记 id>.json`，各自续导、各自在启动时提醒。
5. **自动找旧库时，登录了就先列 0.1 里同一个账号的库，再列 0.1 的本机库。** 别的账号的库不列，导完的摘要里照旧算进「没导入的账号资料库」。0.1 认账号库，看的是它登记表里每个库记的 owner（`{"kind":"account","subject":<user.id>}`），这里也照这个认，所以 0.1 早期认领给账号的 `legacy` 库也找得到。两边算账号库目录名的办法核对过：都是 SHA-256(账号 id) 前 16 字节的十六进制；新版多一步去掉首尾空白，账号 id 没有空白时结果一样。列表不靠这个名字；只有登记表读不出来时才靠它：那时照文件夹找（0.1 自己会打开的 `databases/` 排在最前，再是 `libraries/local` 和 `libraries/account-…`，`locate::discover_or_known`）。「选择文件夹」照旧能选任何一个 0.1 库，只有一种不行：登录着一个账号，选的库登记在另一个账号名下（`locate::owner_of`），当场拒绝，不然甲的书会传到乙的账号里。

### 本机原来的书和重复导入（2026-12-28）

- **先在新版里写了书、再导入：书跟着过去。** 换到新书库时，原来的本机书库记进 `libraries.json` 的 `settling.moveIn`（注销账号以后搬书用的同一份记录，[m35](m35-account.md)），App 在后台把里面作者自己的书、项目模板、模块和技能搬进来（`dr-app/src/take_over.rs`），中途退出下次接着搬；没动过的示例书不搬（App 自己在后台补的链接不算动过，`dr-samples` 的 `links_the_app_adds_leave_a_sample_untouched`）。书的 id 在新书库里没人用过就不变。里面的 id 和只记在这台设备上的东西（Markdown 文件夹的账、对话名字和图片、历史点）也一样跟着来，见 m35。原来的书库留在磁盘上。
- **同一个旧库再导一次：已经在这里的书不动。** 打开着的书库里有的书（`receipt::books_here`；示例书在 0.1 和新版里是同一个 id，要有导入回执才算）不再从旧版导，摘要里写「这台设备以前导入过，这次没再导入」。全都有了就什么都不写、不换书库；旧版里多出来的书单独导进新书库，其余的照上一条搬过去。导过以后又在 0.1 里接着写的字不会合进来。在新版里永久删掉的书会再导。
- **导入期间关掉窗口不影响导入。** 导完照样换书库，对话框在下一个打开的窗口里接着显示。

### 界面上的字

只复用现有的对话框：列表、进度、出错。新加两句，改了一句，九种语言（`dr-i18n/own/`）：

| 用在哪 | 键 | 中文 |
| --- | --- | --- |
| 被拒（本机或服务端已有书），「无法导入」对话框的正文 | `import.v1.refused.account_has_books`（新） | 这个账号在新版里已经有过书，不能再导入一次；云端的书会自己同步过来。这台电脑的旧版里还没同步出去的内容不会跟着来：要单独拿出来，先登出账号，再用「选择文件夹」导入它。（2026-12-28 改，原来是「这个账号已经有书了，直接同步就行。」） |
| 没导成 | `import.v1.failed.*`（新，2026-12-28） | 旧版还开着、旧库比这一版新、磁盘满了、只有账号的库、不是旧库、文件坏了，各一句，说清怎么办；别的只说没导完、可以再导一次，导入自己的原话（英文）写在下面一行。「只有账号的库」在没登录时带「登录」 |
| 登录着，选的是另一个账号的库 | `import.v1.refused.other_account`（新，2026-12-28） | 这是另一个账号的资料库。请登录那个账号，再导入它。 |
| 导完的摘要 | `import.v1.summary.account_libraries_left`（改） | 文件夹里还有 {{count}} 个账号资料库没导入（去掉了「，等账号功能做好」） |

复用的旧文案：列表里账号库那一行写 `settings.rail.account`「账号」（本机库照旧写「本地」）；问不到服务端写 `settings.hosted.account_errors.generic`「未能完成操作，请检查网络后重试。」，登录过期写 `settings.hosted.account_errors.UNAUTHORIZED`「登录已过期，请重新登录。」。

### 已知边界

- **第二台设备 0.1 库里多出来的字进不来。** 原来设想的「之后的设备只拉 v2，自己多出来的改动逐篇提示作者」没做，现在是直接拒绝第二台导入。
- **导完换库前才被拒时，导好的目录留在数据目录里**，不登记、不删；续导指针还指着它，下次再导同一个旧库还是先问服务端，照样被拒。

### 测试

`dr-view-import/tests/account.rs`，全部对着本机回环的 `FakeSyncServer`、合成令牌，旧库用 `dr-import-v1/tests/common` 的合成 0.1 库：

| 测试 | 证明 |
| --- | --- |
| `signed_in_the_import_becomes_the_accounts_library_and_a_second_device_syncs_it` | GPUI 测试平台上从对话框导入：导完打开的是新目录，`libraries.json` 里账号那一行 id 和 owner 不变、改指新目录，没有多出本机书库；账号状态跟着改；导入期间服务端没收到任何东西；同步一次以后第二台设备（另一个数据目录）登录同一账号，同步拿到的每篇文档和第一台一样；它再导被拒（`AccountHasBooks`），数据目录里没留任何导入的东西，`libraries.json` 逐字节不变，服务端没多记录；0.1 源库的每个文件字节、大小和修改时间都不变 |
| `the_dialog_refuses_an_account_that_has_books_here_or_on_the_server` | 服务端已有别的设备传的书：点「开始」后对话框显示上面那句，什么都没写，打开的还是原来的空账号书库；同步进来以后再选旧库，当场就拒 |
| `the_dialog_refuses_when_the_server_cannot_be_asked` | 断网、令牌被拒、服务端 503：分别显示两句复用的旧文案，什么都没写 |
| `without_the_accounts_session_nothing_is_asked_and_nothing_is_written` | 没给会话、会话是别的账号的、走不带检查的旧入口：都拒绝，一次请求都没发，什么都没写 |
| `an_interrupted_account_import_keeps_the_accounts_library_and_carries_on` | 还没写就取消：什么都没留；写到一半立刻停：`libraries.json` 不变、账号书库还是空的、服务端没东西，续导指针只在账号那一份里；接着导完同一个目录，换上去以后账号指向它；退出登录后照旧导进新的本机书库，账号那一行不受影响 |
| `signed_in_the_list_offers_the_accounts_own_01_library_first_then_the_local_ones` | 0.1 的目录名算法和新版一致；登录时列表先是这个账号的库，再是本机库，别的账号的库进「没导入」；认领给账号的 `legacy` 也认得出；登记表坏了时照文件夹列出同样几个库 |
| `what_the_open_library_gets_meanwhile_does_not_stop_the_import` | 导入占下账号以后，开着的书库先把这一批同步回来，作者又在里面建了一本带图片的书：照样换到导好的书库，两本书和图片都在，第二台设备同步到的一样 |
| `another_accounts_01_library_is_not_imported_into_this_one` | 登录着一个账号，选另一个账号的 0.1 库：拒绝，什么都没写；登记在自己名下就能导 |

另有 `dr-account` 的 `an_account_library_moves_once_to_an_imported_directory_and_keeps_it`（只能改指当前账号、当前那个目录、数据目录里一个已存在的子目录；改指以后退出再登录、冷启动都打开新目录）和 `dr-sync` 的 `an_account_feed_is_empty_until_anything_is_recorded_and_errors_are_never_empty`。

### 真窗口验收（调试桥）

2026-11-20，macOS 副屏，开发版带调试桥，两个一次性 profile（跑完删掉），对着本机回环的 `fake_sync_server` 和合成令牌（`DRIFTING_DEV_API_BASE_URL`、`DRIFTING_DEV_EPHEMERAL_SECRETS=1`、`DRIFTING_DEV_SYNTHETIC_TOKEN`），旧库是场景的 `legacy: sample-v3`（合成的 0.1 库）。没碰作者的库、没连真实服务。场景和日志在仓库外 `~/Drifting-autopilot-logs/m10-account-import-1120/`（`a.json`、`b.json`）。

1. 第一个 profile：启动后用合成会话登录，打开的是 `libraries/account-…`、同步已连上、书架是空的；导入合成 0.1 库，摘要「1 本 · 40字」「已导入」；之后打开的是 `reimport-v5-…`，同步仍是连上的、没有待传的文档和文件。假服务上有 25 条记录（正文和书目的 Loro 更新、图片）。17 步全过。
2. 第二个 profile：启动后同一个账号，打开自己的 `libraries/account-…`，同步把《阿Q正传》拉了下来，书架上有它；再导同一份合成 0.1 库，对话框「无法导入 · 这个账号已经有书了，直接同步就行。」，假服务上还是 25 条。12 步全过。

### 检查

合并 `main`（`c3997b8e6`）后在 `next/` 跑：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`RUST_TEST_THREADS=1 DR_UI_REQUIRE_FONTS=1 cargo test --workspace --locked --no-fail-fast`（3158 通过、0 失败、21 项原有忽略）、`cargo xtask check`（全部门禁通过；测量证据 22 份过期、15 份旧格式照旧只是提示）；仓库根 `pnpm public:check`、`pnpm ci:contract:check` 通过。把「开始前问服务端」那一处去掉再跑，`tests/account.rs` 有三条失败（导入留下了东西），放回去全过。日志在仓库外 `~/Drifting-autopilot-logs/m10-account-import-1120/checks/`。

### 代码位置

- `next/crates/dr-view-import/src/reimport.rs`：`locate`（找打开着的书库属于哪个数据目录，账号书库在 `libraries/` 下）、`entry_of`、`pending_pointer`、`commit_selection` 的两种登记、`AccountCheck`、`Refusal`、`library_is_empty`、`import_for`。
- `next/crates/dr-view-import/src/flow.rs`：`find_libraries`、选库时的本机检查、开始时取会话、`Msg::Refused`、换库前的再检查、换完调 `follow_library_registry`。
- `next/crates/dr-account/src/library_registry.rs`：`adopt_for_account`、`registry_lock`；`client.rs`：`reload_active_library`。
- `next/crates/dr-sync/src/client.rs`：`stream_is_empty`；`engine.rs`：`claim_account`。
- `next/crates/dr-view-account/src/lib.rs`：`follow_library_registry`。

## 内核 v5：0.1 导入收尾、素材夹、素材说明／出处批注与清单投影（T8，2026-11-15）

### 做了什么（大白话）

1. **续传前缀升到 `reimport-v5-`。** `dr-view-import/src/reimport.rs` 的新库目录前缀与待续传指针改为 `reimport-v5-` / `reimport-v5-pending.json`，与 `dr-import-v1` 的 `5:<sha256>` 续传标记对齐；磁盘上已有的 `reimport-v3-` 与 `reimport-v4-` 未导完目录、清单、指针原封保留且拒绝续传。
2. **所有正文里的清单项都投出批注，且勾选按文档隔离。** 0.1 里未链待办的清单行（如关闭了「清单项变待办」的笔记里的任务行）在导入时同样按 `CommentId::for_projection(NoteTask, doc, block)` 投出 `CommentOrigin::Task` 批注（打勾为已解决、未打勾为未解决）；`ticks` 查找表改为按 `(DocId, block_id)` 建键并在目标文档内优先解析旧块 id，跨文档复制的相同块 id 互不串勾。
3. **同字节素材合并后保住第二个素材夹与全部引用。** 两个旧图片／PDF 素材字节相同且分在两个素材夹时，`dr_samples::v3::file_folders` 会把两个原素材夹（连同各自上级）都在素材库里重建，后一个保留为空素材夹；`legacy::BookRows::asset_aliases` 记录被合并掉的 `project_asset.id`，使批注、关系、正文文件链接与正文 `materialEmbed` 嵌入全部改指留下的那个文件 id，新库里只存一份文件字节。
4. **素材上的说明与出处转为已解决的普通批注。** 0.1 素材上的非空说明（`notes_json`）和合法出处（`provenance_json`：生成的图片写清模型／主体或提示词／风格／附加提示词／生成对象／生成时间，换下的立绘写清原要素与换下时间）各自变成一条 `status = Resolved`、`origin = Manual`、`author_kind = User` 的批注，时间取旧素材 `updated_at`（无法解析则回退到本次导入时间）：图片和 PDF 挂在对应的整份文件上（`target = Asset(asset_id)`，同字节合并时挂到留下的那份文件上），笔记挂在整条笔记条目上（`target = Entry(note_id)`，`module = None`），审阅栏按「未解决」筛不显示；原始 JSON 照留 `import_original`。没有文件的图片／PDF 素材在 `MaterialDropped::WithoutFile` 中同时保留原说明与直接批注计数，只装缺文件素材的素材夹单列为 `UnimportedFolder`（「里面的素材因缺少文件未能导入，这个素材夹没有重建」）。
5. **中文摘要（`summary.md`）对齐格式 5。** 首行改为「旧库里有 …；共导入 …」，新增格式 5 映射说明段（笔记进入「文本素材」层级、图片和 PDF 进入素材库同名素材夹、指向图片和 PDF 的正文链接保留为文件链接、待办和清单项变成批注且不带优先级、故事线关闭层级开关并开启「收别处的条目」），素材说明与出处只报「已转为已解决的批注」条数（不再逐条列出原文），补齐 `task-todo-link-replaced-by-projection` 与 `task-status-follows-tick` 的中文说明及逐条待办状态变更明细，将 `SameFile` 独立到「合并为同一个文件的旧版素材」小节，并清理内联字段中的换行符以免打断 Markdown 列表。

### 测试与代码位置

- `dr-import-v1/tests/v3_import.rs`：更新 `compare` 与完整夹具断言（未链待办的打勾清单行 `tp2` 投出已解决批注、图片与笔记的说明和生成出处变成对应目标上的已解决批注）；新增永久回归测试 `note_order_in_folder_and_cross_doc_checklist_ticks_stay_independent`（同素材夹两篇笔记先后与 id／插入顺序相反时顺序保住、跨文档同块 id 的勾选互不干扰、状态与勾不一致的待办写入 `summary.md` 明细）、`merged_duplicate_files_rebuild_second_folder_retarget_all_references_and_report_cleanly`（同字节双素材跨素材夹合并、引用与嵌入及说明批注全归到保留文件、缺文件图片保留说明与批注计数及 `UnimportedFolder` 措辞、源库字节与 `mtime` 不变）与 `material_descriptions_and_provenance_become_resolved_manual_comments_hidden_from_open_filter`（生成图片说明＋出处、PDF 说明、笔记说明、同字节立绘出处＋说明＋回退时间、空白说明不生批注、`comment.list` 按 `open` 过滤不显示、`import_original` 保留与 `summary.md` 只记条数）。
- `dr-view-import/tests/import.rs`：验证导入后素材说明批注在 `comment.list` 的 `resolved` 中可读、`open` 中不出现，以及 `reimport-v5-` 中断续传成功且同目录下的 `reimport-v3-` 与 `reimport-v4-` 未完成产物及 0.1 源库完全不变并拒绝续传。
- 代码：`next/crates/dr-samples/src/v3/catalog.rs`、`next/crates/dr-import-v1/src/{legacy.rs,book.rs,v3.rs,run.rs,receipt.rs,prose/plan.rs}`、`next/crates/dr-view-import/src/{reimport.rs,view.rs}`。

## 数据层第八步：素材夹、指向文件的链接、清单待办（DY，2026-11-15）

大白话：0.1 里装图片和 PDF 的素材夹，现在在素材库里重建成同名、同样套着的素材夹，图和 PDF 住进去（以前只记一串「原素材夹路径」）；正文里指向图片和 PDF 的链接导成指向那个文件的链接（以前变成普通文字），只有素材本身没有文件的才变成普通文字、逐条记在回执里；批注上的优先级不带过来；清单项不再链到待办，行自己的勾留着，0.1 里状态和勾对不上的以勾为准。

- 映射在 `dr_samples::v3::file_folders`（素材夹 id、名字、上下级、先后照 0.1；文件住进它第一个有素材夹的素材那一个），导入和 `dr_testkit::seed` 共用；装笔记的素材夹照旧变成「文本素材」下面的层级，两样都有的两边各建一个。
- 回执新增三条说明：`comment-priority-dropped`（有说明文字）、`task-todo-link-replaced-by-projection`、`task-status-follows-tick`；`unlinked_asset_links` 只列素材没有文件的那几处，`summary.md` 的明细标题跟着改。
- 测试：`dr-import-v1/tests/v3_import.rs` 的 `step8_asset_library_imports_folders_direct_comments_relations_and_file_links`（原来的 `step7_…_unlinks_prose` 改写：断言素材夹、文件住处、指向图片的链接、没有文件的那一处、不带优先级）和 `a_checklist_todo_whose_state_disagrees_with_its_tick_imports_as_the_tick`；`tests/import.rs` 与 `src/prose/{plan,mod}.rs` 里断言「任务行链到待办、没有自己的勾」「批注带优先级」的旧断言照新规则换掉。

## 内核 v4：统一条目导入收尾（T4，2026-11-13）

### 做了什么（大白话）

1. **0.1 旧库直接导入成统一条目模型（书格式 4）。** 原书稿／构想／要素／故事线四个根、幕分组、构想分组、分类、要素分组、故事线、有幕时顶层创建的「幕」轨道、按需创建的「未归属」泳道都打开条目自己的「层级」开关；章节、构想、要素以及未绑定构想的合成幕条目都关闭「层级」开关。
2. **说明、写作日与检查点各归其位。** 分类与故事线的旧说明写进条目模板的「说明」正文模块（`body:<entry>/mod-description`，`in_book = false`，不参与成书字数与导出），不再产生单独的 `/about` 文档；写作日写入书旁边的 `stats:<book>`；~~`checkpoints:<book>` 只写确定性创世提交，不为 0.1 历史编造整条目检查点~~（2026-11-21 改：格式 5 的「历史快照」只读条目快照点，导入后 0.1 的历史在对话框里是空的；现在每一行有正文版本的历史写一个点，只记这一行有的东西，0.1 没记的就是导入时的样子，见页首「0.1 的历史快照进条目的『历史快照』」和「历史快照」里「条目快照点」）。
3. **续传与旧前缀隔离。** 新导入目标目录和待续传指针使用 `reimport-v4-` 前缀，内核级续传标记使用 `4:<sha256>`。此前留下的 `reimport-v3-` 未完成目录、清单与指针原封保留在磁盘上，既不删改也不续传。
4. **界面与摘要文案切到新模型。** 九种语言的导入对话框（标题、独立新库说明、切换提示）不再把新库称为 `v3` 库；`import-v1/summary.md` 中文摘要改为「旧版正文模板写成了条目模板的初始正文，新建条目照它开头」，不再提旧模板二分。

### 定下的事

- 按 `kernel-v4.md` §10、§11、§14 落地：模板不再二分、条目不再写每条目的允许模板列表（`allow` 已取消）、有幕时复用每本书自带的内置「幕」模板（`TPL_ACT_TRACK`）创建顶层「幕」条目并挂入默认时间线视图顶部。
- 源 0.1 资料库在首次导入、重复导入跳过、取消与续传全过程中保持只读：字节长度、SHA-256 与文件修改时间（`mtime`）均不变化。

### 接口／存储变化

- `dr-view-import/src/reimport.rs`：目标目录前缀 `reimport-v4-`，待续传指针 `reimport-v4-pending.json`；拒绝非 `reimport-v4-` 身份的目标与篡改指针，保留既有 `reimport-v3-` 文件不动。
- `dr-import-v1/src/v3.rs`：`mapping_key` 前缀从 `3:` 升为 `4:`，阻止对旧格式中断目录误续传。
- `dr-import-v1/src/run.rs`、`tables.rs`：每本书落盘前先写入 `stats:<book>` 与仅含创世提交的 `checkpoints:<book>`，再写格式 4 的 `book:<book>`；`writing_day` 归属 `stats-doc`。（2026-11-21 起书目存好以后再往 `checkpoints:<book>` 写 0.1 历史的条目快照点。）
- `dr-i18n/own/*.json`（经 `sync-locales.py` 同步到 `locales/*.json`）与 `dr-import-v1/src/receipt.rs`：更新九语导入对话框文案与 `summary_zh` 模板说明。

### 测试

- `dr-import-v1/tests/v3_import.rs`：
  - `compare` 逐项核对导入后全部原层级条目 `is_level() == true`、全部章／构想／要素／合成幕条目 `is_level() == false`、四类内置层级模板「说明」模块 `in_book == false`、库内不存在任何 `body:<entry>/about` 文档、`stats:<book>` 写作日一致、`checkpoints:<book>` 为空且版本向量等于创世提交（2026-11-21 改：点和 0.1 历史的标签一一对上，只有创世和导入者写过）；
  - `every_inventory_row_imports_into_real_v3_documents_with_history` 在首次导入与重复导入后核对源目录全部文件的哈希、字节数与 `mtime` 不变；
  - `unified_entry_v4_side_documents_summary_copy_and_format3_resume_guard` 核对零写作日（2026-11-21 起也零历史快照）旧书仍写出仅含创世提交的 `stats:<book>` 与 `checkpoints:<book>`、`summary.md` 文案不含退役术语、以及带 `3:` 旧标记的中断目录被拒绝续传且不改动源目录。
- `dr-view-import/tests/import.rs`：
  - `reimport_v4_continuation_preserves_unfinished_v3_targets_and_refuses_to_resume_them` 核对 `reimport-v4-` 中断续传成功，同时同目录下的 `reimport-v3-` 未完成目录、清单、指针与 0.1 源目录的哈希、字节数和 `mtime` 完全不变，且直接调用或篡改指针指向 `reimport-v3-` 均被拒绝；
  - `reimport_dialog_copy_is_localized_in_all_nine_languages_without_mapping_json_or_paths` 核对全部九种语言的导入文案均不含 `v2`、`v3`、旧模板二分词或内部目录前缀。

### 真窗口冒烟

- 在副屏（`DRIFTING_WINDOW_DISPLAY=secondary`）与独立开发 profile 下，使用合成 0.1 夹具（`sample-v3`，《阿Q正传》）驱动真实窗口走完「打开导入就绪对话框 → 点击『导入到新库』 → 完成后书架显示『过去一年 1234 字／在写 1 天』与新书卡片 → 点击『完成』 → 打开导入后的《阿Q正传》核对『幕』／『未归属』／『人物』的 `level = true`、章节与要素的 `level = false`、正文与底部时间线『幕／主线／未归属』三轨渲染 → 正常退出」，22 步全部通过。

### 代码位置

| 路径 | 职责 |
| --- | --- |
| `next/crates/dr-samples/src/v3/catalog.rs` | 0.1 书目与历史元数据回放为统一条目（`level`、「说明」模块、内置「幕」模板、伴随侧文档） |
| `next/crates/dr-import-v1/src/{v3.rs,run.rs,tables.rs,receipt.rs}` | `4:` 续传标记、`stats:<book>`／`checkpoints:<book>` 落盘顺序、`writing_day` 映射与中文摘要 |
| `next/crates/dr-view-import/src/{reimport.rs,flow.rs,view.rs}` | `reimport-v4-` 独立目标库准备、续传、旧前缀隔离与导入对话框 |
| `next/crates/dr-i18n/own/*.json` | 九语导入对话框文案源（由 `script/sync-locales.py` 生成 `locales/*.json`） |
| `next/crates/dr-import-v1/tests/v3_import.rs`、`next/crates/dr-view-import/tests/import.rs` | 统一条目导入、`reimport-v4-` 续传与源库只读永久回归测试 |

## K3 前半段：旧库的 v3 导入清单（2026-11-09）

分支 `codex/k3-import-v3`，从 `main` 的 `671b3d61` 开始。这一段只补测试数据和只读清单，现有 v2.2 导入流程照旧；不依赖尚未合入的 K1 v3 接口，也没有改 `dr-model`、`dr-doc`、`dr-store`、`dr-testkit`、`dr-workspace` 或样书。

- `tests/common/v3_fixture.rs::build` 在原 `common::build(true)` 上补齐映射数据，原夹具及其精确计数保留，供现有导入／界面回归使用。新增正文不另写语料：空正文或复用 common 已有的合成正文；资源仍是 common 的合成字节。所有数据库只在临时目录生成。
- `tests/common/v3_manifest.rs::read` 用 SQLite **只读打开**旧库并开启 `query_only`，按书读取；不做迁移、不打开新库、不创建 Loro 文档。返回 Rust 纯数据 `Manifest`，不提交清单 JSON。
- 清单的 `Entry`、`LeafTemplate`、`Body` 是**测试用的来源引用**，不是另一套 v3 存储结构，也不是目标 UUID／模块 id。后半段为实际结果建立来源到目标的对应后，逐项比较住处、模板、字段、归属、视图、正文和保留内容；不能只比总数。正文保留完整旧 JSON（块 id、标记、人物链接等），后半段经既有正文解析规则规范化后逐段核对；对称关系按无序端点对核对，实际目标 id 的规范排序留到后半段。

按 `kernel-v3.md` 映射表逐行核对完整夹具：

| 映射行 | 旧库的数据 | 清单要求 |
| --- | --- | --- |
| 幕 | 2 幕，第一幕绑定一个构想，边界为 0／20 | 书稿下 2 个分组层级，保留名字、颜色、边界来源；绑定另记 1 条关系意图，类型和方向待定。2026-12-04 起另出 2 个标尺钉（幕变成标尺钉，待协调 22）：第一幕带长度、绑那个构想，第二幕按它有没有章决定是一段还是刻度末尾的一个点 |
| 章节 | 4 章：幕前、第一幕内 2 章、第二幕内 1 章；书序 -5／5／12／25 | 4 个「章」叶子，住处和树内顺序按书序；叙事序不参与分幕 |
| 构想 | 2 条，分属嵌套的构想分组，保留看板坐标 | 2 个「构想」叶子，看板坐标进 layout；其中一条有旧故事线归属 |
| 有叙事序但无故事线的章节／构想 | 各 1 条，叙事序 18.25／12 | 另建「未归属」泳道、2 条归属、2 个位置；不为它们擅设主归属。「未归属」取自旧界面的 `bottomTimeline.synthetic.unaffiliated` |
| 构想分组 | 2 层嵌套分组 | 2 个层级，保留父子、名字、颜色及排序来源 |
| 分类 | 2 类；人物类带「年龄」字段模板、正文模板、说明及手摆网格坐标；另一类模板正文为空 | 2 个分类层级、各自的叶子模板；人物类的字段、正文初始内容和说明各有独立来源，空正文不吞掉另一类的叶子模板 |
| 要素 | 2 个，分别位于两类中同名的「同行」分组；带别名、摘要、立绘、同名字段值及额外键值 | 2 个叶子、2 个按分类区分的分组层级；「年龄=35」进字段，住处／职业进键值表，原顺序按旧 JSON 投影；关系图固定坐标来自交接清单 |
| 故事线 | 2 条，插入顺序与 `order_key` 顺序不同；一条有章节模板、说明和键值，另一条模板为空 | 2 个泳道层级，按旧顺序摆进默认视图；生成 1 个自定义章叶子模板，空模板的线使用基础章模板；现有章不因这条线的默认模板而被换模板 |
| 所属故事线、主故事线 | 章节 3 条归属、2 条主归属；构想 1 条归属、1 条主归属 | 原 4 条归属，加上未归属泳道的 2 条，共 6 条；主归属共 3 条。一章归属两条线，在视图里只有一个位置 |
| 时间钉 | 2 个，1 个绑定构想，位置 11.5／6.25 | 默认视图 2 个标尺钉（都是一个点，没有长度），绑定照旧；旧表没有颜色列，不猜颜色 |
| 按书序看法、幕轨 | 交接设置带 `timeline-view=book`，旧库有幕 | 保留来源证据，不生成书序视图或幕轨；书序只进树。2026-12-04 起幕轨这种东西本身没有了（幕是标尺钉） |
| 其余内容照搬 | 补丁 1；情节规划 1（2 行、1 列、1 格）；批注 3、待办 2；现有关系 4；素材 2、素材夹 1、资源 1；项目事实 2、项目级故事线字段模板 1、记忆 1、写作日 1 | 保留全部原始列、富文本 JSON、锚点、网格位置键、类型约束、设备键和资源哈希；另列批注的正文目标、补丁所属条目／源正文、情节规划所属条目及关系端点的新种类意图。派生 TODO 的新 id 和真实模块 id 等 K1 后再计算 |

合计：**15 个层级、8 个叶子、5 个叶子模板、6 条归属（3 条主归属）、1 个默认视图（3 条泳道、4 个位置、2 个时间钉）**（这是这段写下时的夹具；后来夹具长大了，钉死的数以 `tests/v3_manifest.rs` 里的 `Counts` 为准。2026-12-04「幕变成标尺钉」在那份 `Counts` 上的改动：层级和叶子各少 1、归属少 2、泳道少 1、位置少 1 — 去掉的是「幕」这个层级、它下面那个顶替的空条目、挂在它上面的两条归属和它们的位置、以及幕轨那条泳道；标尺钉多 2，两个幕各一个，于是是 17 个层级、9 个叶子、6 条归属、3 条泳道、5 个位置、4 个标尺钉）。层级数含小说结构的四个入口；叶子模板数只数本夹具需要的基础「章／构想」2 个、按分类生成的 2 个和故事线生成的 1 个，不把 K1 可能复制的其他未使用内置模板钉死。1 条幕绑定的关系意图不冒充现有的 4 条关系。

`pending` 显式列出未决定的映射，当前完整夹具有四类，见待协调 22–25。损坏／无法直接放进树的数据也保留来源并报告，不自动编新住处或覆盖同名字段，见待协调 26。旧层级颜色的目标存储也需等 K1 确认，见待协调 27；清单的 color 只记录来源值。

新增 `tests/v3_manifest.rs` 的契约回归：逐行数据与计数、幕前／幕内住处和书序、嵌套分组、分类模板和字段分流、同名要素分组不合并、两条线一个位置、未摆放不补坐标、时间钉绑定、原始内容及目标、修改旧库后清单随之改变、缺分类／环／重叠幕边界／悬空归属、重复字段和坏模板、按书隔离、两次读取一致、读取前后旧库和资源的字节及修改时间不变。验收命令：

```bash
cd next
cargo test -p dr-import-v1 --test v3_manifest --locked
```

前半段交回时，真正导入成 v3、派生 id／锚点改写、导入后逐项读回及两本样书改成 v3 均留到 K1 合入后继续；后续进展见下面的「K3 后半段」。旧性能证据没有重测。


### 交回（K3 夜间队列）

- 包含：前半段的完整合成旧库、只读导入清单、逐行契约和待协调 22–27。此为前半段交回时的记录。
- 同步 main 前的检查：fmt、完整 workspace Clippy、xtask、根目录 public:check 均通过；单线程全 workspace 测试 1809 通过、22 忽略、0 失败。新增清单 9 项、原导入 41 项单元／15 项整库／1 项索引、导入界面 8 项均通过。
- 默认并发的首次全套在 `dr-view-shelf` 的 `the_cards_carry_their_covers_and_days_and_the_button_turns_them` 等待 10 秒处超时（当时一分钟负载约 91）；同一测试二进制原样单项复测通过，随后 `cargo test --workspace --locked --no-fail-fast -- --test-threads=1` 全部通过。未改书架代码或超时。审计 0 个漏洞、12 条现有通知；14 份过期测量和 15 份旧格式证据照旧保留。
- 同步后检查：已用 `4d5e11eb` 合并 main `42999fa3`，在 `CARGO_BUILD_JOBS=3`、`RUST_TEST_THREADS=1` 下依次跑 overnight 要求的四条 Cargo 命令，全部通过；完整 workspace 测试 **1892 通过、22 忽略、0 失败**。根目录 public:check 通过（5338 个候选文件）。xtask 审计 955 个锁定依赖，0 个漏洞、12 条现有通知；14 份过期／15 份旧格式测量照旧。
- 前半段交回：`handback/k3` 包含功能提交 `72bc9bb2`、同步 main 的 `4d5e11eb` 及本节验收记录。相对 main 只改本模块文档和 dr-import-v1 的四个测试文件；没有改五个受保护 crate、样书或依赖文件。交回前核对 overnight 的退回记录为空。待协调仍为 22–27；本段不自行改方案。
- 下一段：按 overnight 每 15 分钟检查 main 中的 `next/crates/dr-doc/src/v3/mod.rs`，接口合入后先查退回记录，再同步 main 做真正 v3 导入和样书；保留 v2.2 导入路径。

## K3 后半段：v3 导入与样书（2026-11-09）

已按夜间队列等待并同步 K1 第 1–4 步，随后依据第三十九批的收据同步 main `324ca07d` 的文档 id 隔离修复。这段只改 `dr-import-v1`、`dr-samples` 和本页；没有修改 K1 的五个 crate 或 v3 结构。仍未决定的映射没有冒充完成：**22、23、25 由调用者明确传入 `MappingChoices`；缺少选择时，返回未决清单，目标书库和设备身份均不写。测试选择只存在于契约测试中。**

- `run::Options.v3=None` 保留 v2.2 导入；`Some(MappingChoices)` 走 v3。开发工具支持 `analyse … --v3`、`import … --v3` 和 `--v3-mapping <choices.json>`。不带映射文件的 v3 导入会返回 `outcome=v3-pending`，不猜作者的选择；文件按公开 Rust 类型读取，不新增磁盘格式或小说默认值。
- 流程继续共用原来的复制／新鲜度门槛、正文规划、历史版本、原文归档、锚点解析、资源复制、回执和取消机制。第二道预检只读副本，检查映射选择和不能无损落位的源数据；当前状态和历史元数据都检查，不让旧读取器的状态容错或字段覆盖变成成功导入。无正文预览／没有所属正文的历史、坏元数据、历史里的重复字段或同字段多值同样前置报告；之后才认领设备、打开目标书库。不存在“先写一半，再发现没选住处”的情况。
- 章节／构想／要素正文写入 `body:<entry>/mod-prose`，分类／故事线说明写入 `body:<entry>/about`，正文模板写入 `template:<book>/<template>/mod-prose`，素材笔记仍用 `material:<id>`。正文和模板先落盘，v3 书目最后落盘。段落 id、标记、实体引用的新种类、派生 TODO id 及其关系端点一同转换；原文定位后直接在目标正文生成光标。
- 首次书目事务调用 `apply_novel_project_template`，使用返回的根层级和视图 id；源分类替换内置默认分类。后续元数据回放按模板找四个根，保留它们的 id，故事线模板的住处绑定实际书稿根。新建的要素分组和「未归属」泳道也生成 UUIDv7，回放时按来源含义复用，不再共用固定的派生条目 id。
- v2 书目只作为内存里的元数据历史回放模型，**不存成目标书目**。每个历史点都经 `dr_samples::v3::sync_catalog` 的 typed writer 写入 v3；存储、历史标签里的书目前沿和回读验证都使用 v3 的版本。要素历史分组改名／换组后不会在当前树留下旧的派生分组。回读区分内置摘要、同名的自定义字段和故事线键值，不因显示名字相同而误报历史不一致。
- 分类各生成自己的叶子模板，字段按旧模板的名字分流，未匹配键值保留顺序；字段定义沿用旧行 id。别名按集合核对。故事线自有键值和项目级故事线字段模板分别进入条目 KV 与 `TPL_STORYLINE/MOD_KV.config.initial_kv`（落实 24）；四类旧层级颜色进入既有 `fields.mod-fields.color`（落实 27）。自定义章模板成为故事线默认值，同时可被该层允许；现有章节仍用原来的章模板。
- 书序由树顺序承载：幕前章在幕之前，幕内章按原序排列；构想树不使用叙事序排序。归属保留原主归属，未归属泳道不擅设主归属；多泳道的条目只写一个位置，无叙事序的不补位置。时间钉绑定照旧，不恢复按书序视图或幕轨。
- 每次书目落盘前检查 v3 的模板／父子／允许模板／归属／泳道／位置／目标存活／自动链接重名／书稿不嵌套约束，检查默认模板可用，并核对 raw 关系与有效关系数量，拒绝需要静默修复的结果。取消后的续导必须使用同一内核和同一映射选择哈希；不能拿 v2 路径或另一套选择续写同一批确定性导入操作。
- `dr_samples::v3::{a_q, pride_and_prejudice, convert, write_book}` 从原来的两份有授权的定义生成真正的 v3 书和正文，不新增语料。全文、所有段落和标记、H1/H2/H3、块 id、分组统计和计数保持一致；锚点按原光标的精确范围重建，不用可能重复的引文搜索。正文更新重复生成一致，书目新建的 UUIDv7 每次不同，存储后可作为 `BookDocV3` 重新打开。本页旧里程碑里「跨库导入的字节完全一致」只适用于 v2.2；v3 不能依赖这项保证跨设备合并独立导入的书，继续遵守待协调 8 的单设备导入边界。
- 按 kernel-v3 的并存规则，App 的旧样书入口和 once-only 逻辑仍供 v2.2 使用；v3 入口已可测试／单独写库，等待 K4 切换应用接线。旧 dr-index 尚未接 v3，v3 导入不运行旧索引派生器；若要求索引，回执记 `v3-index-awaits-k4`。向带旧派生器的已开库写 v3 会先拒绝，避免生成错误的空索引。见待协调 31。

`tests/v3_import.rs` 从前半段的独立只读清单逐项核对真实库：15 层级、8 叶子、5 个必需叶子模板、6 归属／3 主归属、3 泳道／4 位置／2 时间钉；逐个核对住处、标题、模板、字段／KV、颜色／坐标、正文／说明／模板、关系端点、批注正文目标、补丁与情节规划模块；3 个历史元数据点全部在 v3 前沿读回，资源复制及锚点有效。还覆盖只导一次、未决项不写目标、不自动修复异常数据、取消续导、拒绝切换内核／选择，以及命令行的未决响应。样书契约在 `dr-samples/tests/v3.rs`。

回读发现并修正合成夹具的三处不合法输入：新增构想应使用 `drifting` 状态；固定网格位置的旧值是 `pinned`（见旧版 `schema/drizzle.ts`），不是 `manual`；“补丁 → 故事线”应使用独立关系类型，不能占用只允许批注／素材为来源的内置关联。旧原夹具没有改；完整夹具的关系数仍为 4，关系类型源行从 2 增为 3、端点约束源行从 2 增为 4。真实库的类似问题只报告／阻止，不套用这些测试修正。

### 首次交回（K3 后半段，已退回）

- 范围：v3 可选导入路径、前置未决／完整性门槛、v3 历史与取消续导、独立清单读回契约、两本样书 v3 入口与契约；v2.2 路径保留。
- 待协调：22、23、25 仍等作者；24、27 已消费 K1 接口并逐项断言；26 的边界为预检阻止、保留原始数据、不自动修复。新增 28–31 明列接口／接线边界，尚不宣称这些输入或 App 全面切换已完成。
- 提交与同步：实现 `d0aa4001`，历史预检补强 `83367661`，同名字段回读修正 `abb6928b`；已同步 main `fe0d7472`，交回前再次 `git merge main` 为已最新，overnight 没有退给 K3 的记录。相对 main 只改两个业务 crate、本页和 Cargo.lock 的一条依赖接线。
- 最终代码检查（`abb6928b`）：`cargo fmt --all --check`、全 workspace Clippy（all-targets／locked／拒绝 warnings）、`cargo test --workspace --locked`、`cargo xtask check` 以及根目录 `pnpm public:check` 全过。**1937 通过、22 忽略、0 失败**，包括本段导入 10 项、样书 2 项、独立清单 9 项。所有 Cargo 命令设 `CARGO_BUILD_JOBS=3`；最终全量测试另设 `RUST_TEST_THREADS=1 RUST_TEST_NOCAPTURE=1`。公开边界检查通过 5365 个候选文件。
- 门槛附带信息：xtask 审计 957 个锁定依赖，0 个漏洞、12 条既有通知；14 份过期测量和 15 份旧格式证据保留，没有以本次契约测试冒充性能重测。
- 过程失败记录：两次全量重跑在 `dr-account::tests::account_library_isolation_preserves_local_and_each_account_separately` 的本地假认证 signup 请求报 Network；另一次在 `dr-view-account::tests::hosted_sign_in_updates_display_name_and_renders_dialogs_and_settings` 报同类错误。相同测试二进制单项原样复测、账号包整包复测均通过；最终关闭输出捕获的全量运行也通过。原因未定，本段没有修改账号 crate，也不把复测通过写成已修复假服务。
- 此次指针为 `67ccafc7`。overnight 的 11-09 14:10 退回记录指出 K1 默认根及模板正文 id 的跨书冲突，K3 后半段未接收；下面的修正替代这次交回。

### 交回（K3 文档 id 退回修正）

- 等到 main 的 overnight「收进来的」出现第三十九批 `handback/k1 → a1ac3c24` 文档 id 隔离修复（main `324ca07d`）后才同步、修改；没有消费未合入的 K1 接口，也没有改 K1 的 crate。
- 导入和样书均消费模板返回的实际根 id；模板正文的生成、历史、目标映射统一传入书 id。书目已经落盘再中断时，续导载入该书目后回放，保持根及视图 id；正文操作和已有历史点不重复。过长或不能往返解析的旧模板复合 id 在只读预检报告 `template-prose-id-not-representable`，不截短、不改名、不写目标（待协调 26 的边界）。
- 永久回归：两本原样书写入同一个临时库，并各自实际写入书稿根说明及基础章模板正文，内容复制自已有样书；断言条目和文档 id 不交叉，分别删除任意一本的全部文档，另一本的文档集合、版本、更新字节、条目和正文保持完整，重新打开仍通过 v3 不变量检查。另测书目落盘后取消续导、根及视图 id 保留、清单逐项匹配和历史点不重复。
- 提交与同步：`3e95fef7` 同步 K1 修复，`e1731c89` 实现及回归，`0b980126` 同步第四十批后的 main；`897551ac` 是作者授权的 M40 最小修复，`9650b424` 同步 K1+K2 第 5、6 步，`7afd38cb` 同步 main `603d984c` 的监管说明和 K4 方案文档。实现主体仍是两个业务 crate、本页和已有 Cargo.lock 接线，唯一跨 crate 例外是获准的 dr-mirror 一行及自动回归种子；没有修改五个受保护 crate。
- 最终检查（代码 `7afd38cb`）：fmt、全 workspace Clippy（all-targets／locked／拒绝 warnings）、`cargo test --workspace --locked`、xtask 和根目录 public 全过。**2033 通过／0 失败／22 忽略**，包含 v3 导入 12 项、样书 3 项、独立清单 9 项以及 M40 的全部 29 项；源码与之前通过 2033 项的 `9650b424` 相同，同步新文档后全套再次通过。公开边界检查 5426 个候选文件；审计 971 个锁定依赖、0 漏洞、12 条既有通知，14 份过期测量和 15 份旧格式证据保留。所有 Cargo 命令设 `CARGO_BUILD_JOBS=3`；最终全量测试另设 `RUST_TEST_THREADS=1 RUST_TEST_NOCAPTURE=1`。
- 首轮全量检查在新增的 dr-mirror 属性测试输入上失败；保留种子后以 `cargo test --workspace --locked --no-fail-fast` 完整收集结果，**2014 通过／1 失败／22 忽略**（单线程、关闭输出捕获），唯一失败见待协调 32。本次 v3 导入及样书契约均通过。没有跳过该测试、删种子后冒称全绿或把失败当作偶发；当时保留最小补丁并保持 `handback/k3` 为 `67ccafc7`，等待作者确认范围。
- 作者随后明确授权这处 M40 最小修复及复验：仅把链接前 `!` 的转义判断改为 `out.ends_with('!')`，并提交属性测试自动生成的失败种子。普通文本中的反斜杠已经由生成器成对转义，不能因为输出以反斜杠加感叹号结尾就认定感叹号已转义。定向 29 项及最终全量均通过，待协调 32 的交回阻塞已解除；main 的 overnight 监管说明也明确同意这一行随 K3 收。没有扩展 Markdown 映射、链接格式或 v3 结构。
- 待协调 22、23、25、28–31 保留；本次不扩大映射方案或应用接线范围。
- 交回操作：检查全部通过后，将 `handback/k3` 指向包含本节最终记录的提交；按队列到此停下，不合进 main，不推送。

## 做了什么（大白话）

1. **能把一个 0.1 的库整本搬进新库了。** 书目、章节和构想、要素、分类、故事线、关系、时间钉、情节规划、批注和待办、补丁、素材和素材夹、构想分组、Project Memory、写作日、资源文件，全部写进 F1 的书目文档和正文文档，存进 F2 的 dr-store。正文从旧库里的缓存（`contentJson`）来，新版完全不读 Yjs。
2. **原库一个字节都不碰。** 导入先把旧库文件（连同崩溃后留下的 `-wal`）逐字节读出来拷一份，复制前后都看一眼文件有没有变；之后所有读取都在这份副本上。0.1 早一些版本的库，在副本上按旧版自己的规则补齐迁移。拷贝前检查旧版是不是还开着这个库（macOS / Linux 用 `lsof`，和旧版开发命令行一样；Windows 用独占打开）。
3. **「一字不差」有证据。** 每篇正文先判断缓存是不是最新（见下文「新鲜度」）。旧版最后一版的交接给每篇记了版本号和哈希，对上就是最新。没交接过、又有证明不了的正文时，**默认拦住**，列出是哪几篇（带标题），给出旧版最后一版的下载地址；作者点「仍然导入」才照缓存导入，回执和摘要里写清这几篇可能少了最后几秒的字。
4. **历史快照也搬过来了。** 旧版每条历史快照都存着当时渲染好的正文，导入时按时间先后依次写进同一篇 Loro 正文，每一版都能检出，每一版一个历史点，时间用旧版的时间。
5. **批注和补丁的位置变成了 Loro 光标。** 旧版存的是「块 ID + 偏移 + 原文」，导入时按旧版自己的规则找回位置（找不到原文就退回整段），再换成一对光标；原文和各段快照照旧保留，「查看原文」「原文已改」还能用。
6. **导入的结果可以复查。** 新库里的回执表（`import_run` 等）记着每本书、每篇正文导入了什么、规整了什么、哪些篇无法证明是最新；新库旁边的 `import-v1/` 文件夹里，`receipt.sqlite` 存着只读搬过来的旧帮手对话和本机设置，`summary.md` 是给作者看的摘要。
7. **两台设备导入同一个旧库，写出的字节完全一样。** 每篇文档用由文档 id 算出的固定「导入对等方」和旧数据里的时间戳写，测试逐字节比过。
8. **旧版交接补上了漏导的按书数据**：字数目标和每日目标、关系类型的颜色、关系图里作者拖动固定的位置，现在记进交接清单的 `books` 一节（以前只能从原始设置里猜，字数目标根本没导）。

### 第二个里程碑

1. **换用 F2 补的接口，导入器里不再有直接写 dr-store 表的代码。**
   - 历史点用 `Library::label_at` / `label_many`；
   - 安装身份用 `Device::adopt`；
   - 回执写进新库自己的 `import_*` 表（dr-store 迁移 `0001`，经 `local_transaction`）。
   - F1 的修正合进来以后，导入的每个提交都带提交信息 `import`，M10 这边没改代码。
2. **能报进度了。** `run::import_with(旧库, 新库, 选项, 回调)`：现在在哪一步、第几本书（共几本、书名）、这一步做了几分之几、整体大约百分之几。整体只增不减，最后正好是 100%。重型库从头到尾回报 1 463 次，两次回报之间最长 0.28 秒（拷贝 243 MB 的旧库时每 4 MB 报一次）。
3. **历史快照里当时的标题、梗概等也搬过来了。** 旧版每条历史快照旁边存着当时的元数据（章节的标题、梗概、状态；要素的名字、别名、梗概、分组、事实；故事线的名字、梗概、事实；分类的名字和模板字段；素材笔记的标题）。现在按时间回放进书目文档：一条历史一个小提交。每个历史点记下的书目文档版本正好是那一刻的，所以以后「按对象恢复」一个导入的历史点，正文和元数据都能恢复。回放完再写回当前的值，最终的书目文档和不带历史导入时完全一样（测试比过）。
4. **导入的历史点不会被 30 天修剪删掉。** 作者可能几个月后才导入，照常修剪的话，旧历史点一进来就会被删掉。所以默认用 `LabelRetention::Kept`，`import` 这个点也一样；想照常修剪可以设 `Options::history_retention`。
5. **导入完就有搜索、大纲和字数。** 导入的最后一步用 dr-index 的派生器把全部文档的索引建好，几个线程并行。核对的结果：
   - 五份库导入后没有一篇索引是落后的；
   - 每篇的字数和 dr-index 自己从文档读出来的完全一致；
   - 每类正文抽一段文字去搜，都能搜到。
6. **导到一半被打断，再导一次会接着导完。** 书目文档现在分段存，所以「这本书导过没有」改看新库里的回执：开始写一本书前先记一行「正在导」。接着导时不会多打历史点、不会重复复制资源文件。新库里已经有、但这台设备没有回执的书（比如从别的设备同步来的），不动它。
7. **证据换成 F8 的新格式。** 测量放在 `examples/m10-measure.rs`。契约类的检查（判为最新的和真值一致、存得一致、往返一致、锚点全是光标、历史点都在而且保留、元数据在各自的历史点上成立、索引不落后、字数一致、搜得到）都在测量程序里当场断言，有一条不成立就不写证据。证据文件里只留测量值。

### 第三个里程碑：导入界面

界面在新 crate `next/crates/dr-view-import/`；应用在 `dr_view_home::init` 后面一行调 `dr_view_import::init`。细节见下文「导入界面」。

1. **从书架进。** 书架左栏的「导入 · Drifting 0.1」弹出系统的选文件夹面板。选旧版的应用数据目录、某个库的根目录或它的 `databases` 文件夹都行，导入器自己认出是哪个库。
2. **导入写进 App 已经打开的那个库。** 新入口 `run::import_into_library`：和以前是同一条路，只是用 App 手里的库、导完不关；搜索、大纲、字数用 App 自己的派生器当场建好。导入在自己的线程上跑，界面不卡。
3. **闸门对话框。** 没交接、又有证明不了是最新的正文时，导入前就停下，什么都不写。对话框按书列出这几篇（类别和标题），给一个去下载旧版最后一版的按钮。点「取消」什么都不发生；点「仍然导入」才照缓存导入。
4. **进度。** 正在导第几本书（「2 / 5 本」）、书名、一条进度条和百分比。导入时对话框关不掉（取消还没做）。
5. **结果摘要。** 导入了几本、一共多少字（和书架上的数一样），每本书的状态和字数；照缓存导入了几篇、文件夹里还有几个账号库没导，也写出来。
6. **书架自己刷新。** 导入往库里写时 F3 照常发事件，书架照常重读；摘要出来时，新书已经在书架上。
7. **原库照旧只读。** 测试里核对过：导入前后旧库文件的哈希和修改时间都没变。

### 第四个里程碑：认领身份、取消、自动找旧库

1. **写作日接上旧版的设备键。** App 打开库时已经带着这台设备的身份（F7）。导入时，这台设备改用旧库的安装身份（dr-store 新加的 `Library::adopt_installation_id`）：马上生效，库里也记下新身份，下次打开不会误判成「换了一台电脑」。之后记的写作日和旧版的记在同一个设备键下。
2. **能取消了。** 进度对话框有「取消」：等正在写的那本书写完再停，没开始的书不导，不会留下半本书；还没开始写书（拷贝、检查时）就取消，什么都不写。
3. **导入时退出 App，先停下导入。** 退出前先请导入写完当前这本书，最多等 1 秒；还没写完就立刻停，最多再等 1 秒（F7 定的，原来是 3 秒加 2 秒）。立刻停下的那本书记成「还在导」，下次再导这个库会接着导完，结果和一次导完一样（测试比过）。
4. **自动找本机的旧库。** 照旧版自己的路径规则找旧版的数据目录，找到本机库就直接列出来让作者点；找不到，或者作者点「选择文件夹」，才弹系统面板。没给 GPUI 打补丁。
5. **在真窗口里点了一遍。** 用 F8 的调试桥开了一个临时 profile 的开发版，旧库是合成的，没碰作者的库。整条路都走通了，还发现了一个英文界面下的折行问题，已经修好（见「导入界面 → 真窗口验收」）。

### 第五个里程碑：没导完的提醒、多窗口

1. **启动时提醒「有一本没导完」。** 导入被立刻停下（退出 App）或崩溃时正在写的那本书，回执里记着「还在导」。App 启动后，通知中心（铃铛）里每本这样的书一条：「《书名》没导完」，下面一个「接着导入」。点了就把它来自的那个旧库再导一次，那本书接着导完，这条提醒随之消失。旧库搬走了（不在原来的位置），点了就像书架入口一样先列本机旧库、没有再弹面板；作者取消的话提醒留着。导入在换到新资料库之前停下的（现在的导入都是这样），只有一条「旧版的资料库还没导完。」，不写文件夹的名字；导入还在读旧库、一本都没开始写时退出 App，也有这一条（2026-12-28）。
   - 导入开始时，回执的 `import_run.summary_json` 里记下旧库的位置（数据库和库根，`source`），提醒据此找回旧库；回执表只在这台设备上，路径不出这台电脑。
   - 接着导时闸门照常重新判断，以前点过的「仍然导入」不算数（旧库可能又改过）。
2. **多窗口时找派发动作的那个窗口。** GPUI 不告诉应用级的动作是在哪个窗口里派发的，所以 `with_workspace` 改成先找当前活跃的窗口（菜单和快捷键都派发到它，点一下窗口也会让它变成活跃的），不是工作区再找最前面的工作区窗口。导入的对话框记住作者是在哪个窗口里开始的，之后的列表、进度、闸门和摘要都画在那个窗口里，作者中途切到别的窗口也不跟过去。

**要作者定的事：没有。** 技术取舍都写在下面，要别的会话配合的列在「待协调」。

### 第六个里程碑：旧模版写成模版文档

1. **旧版的要素模版和章节模版，导进来就是新版的模版文档。** 旧版每个分类有一份「要素模版」（新建这一类要素时正文照它开头），每条故事线有一份「章节模版」（主故事线是它的新章节照它开头），存的是编辑器 JSON。F3 第七轮把模版做成了独立的正文文档（`template:category:<分类>`、`template:storyline:<故事线>`），新建时用 `insert_copy` 整篇抄过去。导入现在把旧的两种模版各写进对应的模版文档，和导正文完全同一套：标题、加粗斜体、人物链接、表格都在。
   - 旧字段（书目文档上的 `element_template` / `chapter_template`）原样留着、只读，和 F3 的约定一样：模版文档登记了就以文档为准。
   - 空的（`{}`，或者只有空段落）不算模版，不建文档；读不出来的记一条 `template-unreadable`，旧字段照留。删掉的分类和故事线（回收站里的）也写，恢复后模版还在。
   - 导入的 peer 是确定的，中途打断后接着导，模版文档收到的是同样的改动、不会重复。
   - 回执的每本书多了 `templates`（写了几份），给作者的摘要里多一句「N 个要素模版和章节模版写成了模版文档，新建的要素和章节照它开头」。
   - 模版文档也建索引（dr-store 给每篇文档都建），所以合成库导入后建索引的文档从 7 篇变成 9 篇。模版不是书的正文（`DocKind::is_book_text`），但 dr-index 原来没看这一条，模版的字会算进全书字数、也搜得到；这一轮顺手改了 dr-index：不是书的正文的文档建一份空索引（和书目文档一样），请 dr-index 的负责会话审（待协调 21）。

## 关键数字

第四个里程碑结束时重测（[m10-m4-import.json](../acceptance/m10-m4-import.json)）：M3 Pro，release，2026-11-08。下表的计数和第二个里程碑一样，时间、内存、进度是这次的。

- **机器负载**：等到一分钟负载降到 10 以下才测，开测时 7.0（第二个里程碑测的时候 8.6，第一个约 5–6.5；负载 25 时同一程序慢 1.5–2.5 倍）。
- **测试库**：五份都是本 worktree 里新生成的合成库，不碰作者的库。
- **真值**：旧版用 Yjs 渲染出的正文（交接用的同一个函数），只用来核对，导入本身不读它。

| | 样书 | 样书·用旧（没交接） | 样书·交接过 | 合成·轻量 | 合成·重型 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 书 / 有正文的对象 | 2 / 156 | 2 / 156 | 2 / 156 | 1 / 80 | 1 / 679 |
| 正文字数（字符） | 70.3 万 | 70.3 万 | 70.3 万 | 27.3 万 | 390.8 万 |
| 闸门 | 通过 | **拦住**：没交接、5 篇无法证明、2 章证明落后 | 通过 | 通过 | 通过 |
| 和 Yjs 真值一致 | 152 / 152 | 146 / 153 | 153 / 153 | 68 / 68 | 619 / 619 |
| 判为最新、其实不同 | **0** | **0** | **0** | **0** | **0** |
| 被拦的几篇里真的落后的 | — | 7 / 7 | — | — | — |
| 存进去读回来和计划一致 | 156 / 156 | 156 / 156 | 156 / 156 | 80 / 80 | 679 / 679 |
| 导出旧版 JSON 再导入，往返一致 | 156 / 156 | 156 / 156 | 156 / 156 | 80 / 80 | 679 / 679 |
| 锚点 → 光标 | 19 / 19 | 19 / 19 | 19 / 19（1 处按原文找回） | 2 / 2 | 10 / 10 |
| 历史快照行 → 历史点（逐版检出核对，全部保留） | 0 | 6 / 6 | 6 / 6 | 0 | 0 |
| 历史元数据回放后在各自的点上成立 | — | 6 / 6 | 6 / 6 | — | — |
| 资源文件（校验后复制） | 7 / 7 | 7 / 7 | 7 / 7 | 6 / 6 | 36 / 36 |
| 建好索引的文档（导入后落后的） | 158（0） | 158（0） | 158（0） | 81（0） | 680（0） |
| 字数和 dr-index 自己读出的一致；每类正文的搜索探针 | 全部；5 / 5 | 全部；5 / 5 | 全部；5 / 5 | 全部；5 / 5 | 全部；5 / 5 |
| 大纲条目 | 2 | 2 | 2 | 204 | 2 586 |
| 整库导入耗时（其中建索引） | 1.06 s（0.17） | 1.02 s（0.17） | 1.07 s（0.17） | 0.73 s（0.07） | 5.10 s（0.87） |
| 峰值内存 | 39 MB | 39 MB | 40 MB | 31 MB | 132 MB |
| 进度回报次数 / 两次之间最长 | 332 / 0.25 s | 338 / 0.22 s | 338 / 0.25 s | 178 / 0.24 s | 1 463 / 0.22 s |
| 旧库 / 新库的数据库文件 | 11.2 / 6.6 MB | 11.5 / 6.6 MB | 11.6 / 6.6 MB | 15.9 / 3.9 MB | 243 / 49.5 MB |

- 「用旧」= 样书上用旧版自己的写入路径在 7 篇正文的 Yjs 里追加了字、不誊缓存（章节、要素、故事线、分类、素材笔记都有），再用旧版的快照服务给两篇各拍 3 份历史（连同当时的元数据）。闸门判出的 7 篇正好是这 7 篇；作者点「仍然导入」后，这 7 篇照缓存导入，和真值不同，回执里记成「无法证明」。
- 「交接过」= 在「用旧」上跑真实的 `runV2Handoff`（153 篇重新誊写并盖章）。导入时 153 篇全部判为「交接时核对过」，和真值一字不差；历史 6 行全部变成历史点，逐个检出和当时的预览一致。
- 重型库的耗时：
  - 拷贝、检查和判断旧库 0.99 s；
  - 建正文 0.97 s；
  - 写进 dr-store 1.07 s；
  - 资源文件 0.85 s（每个文件都落盘同步）；
  - 打历史点 7 ms，回执 0.14 s；
  - 建索引 0.87 s（680 篇，最多 8 个线程）。

  不算建索引是 4.2 s，第二个里程碑是 4.7 s（负载 8.6），第一个是 4.4 s：第三、第四个里程碑加的入口拆分、取消检查、认领身份几乎不花时间，差别主要是负载。
- 新库比第一个里程碑大（重型库 16.5 → 49.4 MB），多出来的是搜索、大纲、字数的索引，主要是全文搜索的三元组。旧库大得多，是因为里面还有同步引擎、投影表和 Yjs 的多份拷贝。
- 重型库里 3 343 段、轻量库里 172 段正文在旧数据里没有块 ID，导入后由 dr-doc 的修复按确定规则补上。
- 样书里的「容器块 ID 改指段落」34 处：引用块自己的块 ID 在新结构里不是段落 ID，引用它的批注、链接改指它的第一段（见下文「正文」）。

## 流程（定稿）

`run::import(旧库文件, 新库文件夹, Options)`；要进度时用 `run::import_with(…, &mut |p| …)`（见下文「进度」）；App 里用 `run::import_into_library(旧库文件, &已打开的库, Options, 回调)`，同一条路，写进 App 开着的库、导完不关（见下文「导入界面」）：

1. **找库**（`locate`）：照旧版 `library_registry.rs` 和 `data_paths.rs` 的规则。旧版应用数据目录（正式版身份的 `AppDirs::data`，F7）里的 `libraries.json` 列出各个库：`legacy` 就是这个目录本身，其他的在 `libraries/<id>/`；每个库的数据库是 `databases/drifting-library.db`，资源、安装身份、Markdown 文件夹状态在库根下。没有登记表就只有 `legacy`；登记表坏了直接拒绝，不重置（和旧版一样）。本机库（`local`）和各账号库（`account-<哈希>`）都能列出来。没登录时导进一个新的本机书库，登录时导进这个账号自己的书库（见「登录状态下导入」）。作者在界面上选的文件夹由 `locate::resolve` 认：
   - 旧版的应用数据目录（有登记表、`libraries/` 或 `databases/drifting-library.db`）：取其中的本机库（没认领过的或认领为本机的 `legacy`，或 `local`；两个都在时取当前打开的那个）。账号库不在这里取，记进摘要；只有账号库时拒绝。要导某个账号库，选那个库的根目录，或登录后从列表里点它（见「登录状态下导入」）。
   - 一个库的根目录（里面有 `databases/drifting-library.db`），比如 `libraries/<id>`。
   - 那个库的 `databases` 文件夹：库根是它的上一级。
   - 别的文件夹：报「不是 0.1 的库」。
2. **暂存副本**（`staging`）：确认旧版没开着这个库 → 逐字节复制数据库和 `-wal`（边复制边算 SHA-256，作为「旧库指纹」）→ 复制前后文件大小和修改时间都没变才算数 → 打开副本让 SQLite 回放 WAL、`quick_check`、合成单个文件 → 迁移级别不是最新就在副本上补齐（`schema`，见下）。副本放在 `<新库>/import-v1/staging/`，导完就删，没导成也删。App 正导着被杀时留下的（还有动手之前核对用的 `<数据目录>/.reimport-v5-staging-*`），下次启动删掉（`reimport::Interrupted`）。
3. **闸门**（`gate`）：给每篇正文判新鲜度，统计同步的未决冲突、缺口、隔离对象；有问题就停（见下文），什么都不写。
4. **逐本书写入**：
   1. 读这本书的全部行（`legacy::BookRows`），解析每篇正文的缓存；
   2. 给每个旧块 ID 找到它在新正文里的段落（容器块 ID → 第一段 / 最后一段）；
   3. 从正文生成的待办（`TODO:` 标记、素材笔记的任务行）换成确定的新 id（`CommentId::for_projection`），所有指向旧 id 的地方（关系、任务行的 `todo`）一起改；
   4. 每篇正文在内存里用 dr-doc 建：先按时间写历史快照的各版，再写当前正文；写完读回来和计划逐段比对；导出成旧版 JSON 再导入一遍，必须得到同一份；再在当前版本上把批注、补丁换成光标并当场解析核对；最后跑一次 dr-doc 的块 ID 修复；
   5. 每篇正文交给 dr-store：`open_doc(创世)` 后 `import(字节, Origin::Import)`，落盘为来源 `import` 的一行；
   6. 书目文档同样在内存里用 dr-doc 建（`book`）。它分段存进 dr-store：先存第一版；之后每回放一行历史快照的元数据，就存一段，再给那篇正文打历史点（`label_at`，这时书目文档落盘的版本正好是那一刻的，见「历史快照」）；最后存写回当前值的一段，加上 dr-doc 的书目修复；
   7. 每篇正文导入时的版本打一个 `import` 历史点（`label_many`）；
   8. 资源文件按 SHA-256 和大小校验后经 dr-store 的资源导入协议复制。
5. **收尾**：回执写进新库（`local_transaction`），关库；帮手对话存档和本机状态写进 `import-v1/receipt.sqlite`，写摘要，删暂存副本。
6. **建索引**：用 dr-index 的派生器重开新库，把落后的文档（这时就是全部）的搜索、大纲、字数建好。派生在最多 8 个线程上并行，dr-store 串行读写。`Options::index = false` 时跳过，下次带派生器打开库时由 dr-store 补上。

### 进度

`progress::Progress { step, book, books, book_name, done, total, overall }`：

| 步骤 | `done` / `total` |
| --- | --- |
| `copying` 拷贝旧库 | 字节（每 4 MB 报一次） |
| `checking` 检查、补齐迁移、判新鲜度 | — |
| `bodies` 一本书的正文 | 篇 |
| `book` 书目文档和历史快照的元数据 | 历史行 |
| `assets` 资源文件 | 个 |
| `finishing` 回执 | — |
| `indexing` 建索引 | 篇 |
| `done` 完成（或被闸门拦住） | — |

- `overall` 是按固定份额估的：拷贝 15 %、检查 5 %、各本书 60 %（按正文篇数加资源文件个数分）、收尾 5 %、建索引 15 %。只增不减。
- 回调在导入的线程上调，界面只应记下最新的一个值，重绘时再读。
- **取消**（`run::Cancel`，`Options::cancel`）分两档：
  - `after_book`（界面上的「取消」）：在书与书之间停。正在写的那本写完，没开始的书在回执里记 `cancelled`；回执、存档、索引照常写。还在拷贝、检查时就停的话，返回 `Outcome::Cancelled`，什么都不写。
  - `now`（退出 App）：在正文与正文之间、写书目文档之前、资源文件与资源文件之间停。正在写的那本记 `importing`，下次接着导；不建索引（下次打开库时 dr-store 补上）。
  - 回执的 `cancelled` 字段记有没有停过。
- 崩溃、或者系统直接结束进程（不走退出钩子），下次再导也会接着导完（见上文）。

一本书导不导，看新库里的回执（`import_book`）和书目文档在不在：

| 情况 | 怎么办 | 回执里的状态 |
| --- | --- | --- |
| 这台设备上导完过 | 不再导入 | `already-imported` |
| 这台设备上开始导了、没导完（中途退出、崩溃） | 接着导 | `imported`，加记号 `resumed-after-interruption` |
| 新库里已经有这本书，但这台设备没有它的回执（从别的设备同步来的，或在新版里建的） | 不动它 | `already-in-library` |
| 都没有 | 导入 | `imported` |

- **为什么不许导第二次**：导入对等方是确定的。同一本书第二次导入时，如果旧数据变过，会在同一批操作 ID 下写出不同的内容，Loro 合并时会悄悄跳过（见「待协调」8）。
- **接着导为什么安全**：开始写一本书之前，回执里先记一行 `importing`。接着导时，已经存进去的文档会再收到同样的更新：确定的对等方、同样的内容，Loro 认出来就什么都不加。已经打过的历史点不再打（同一个标签、同一个版本、同一个时间）；已经复制的资源文件按 SHA-256 认出来跳过。测试里把一次完整导入的回执改回 `importing` 再导一遍：书目文档逐字节不变，历史点一个不多。
- 这是第二个里程碑改的。第一个里程碑里书目文档一次存完，「书目文档在」就等于导完了；现在它分段存，就得看回执。

### 补齐迁移（`schema`）

旧版 `crates/drifting-core/src/database.rs` 里和 Drizzle 绑定的那部分照搬：`__drizzle_migrations` 里记的每一条必须是已发布迁移的前缀（`created_at` 等于日志的 `when`、`hash` 等于文件的 SHA-256），比已知的多就报「旧库比导入器新」，对不上就报「不是 0.1.0-alpha.1 以后的库」；缺的迁移在一个事务里、关掉外键补上。19 个迁移文件不拷贝，由 `build.rs` 从仓库的 `drizzle/` 嵌进来，`schema.rs` 钉住每个文件的 SHA-256（改了已发布的迁移就编不过测试）。不拷贝是因为基线 SQL 里有已退役同步提供方的名字，拷进来会触发退役守护测试；阶段 7 删旧客户端时把文件搬进本 crate，并更新守护名单。

## 新鲜度和闸门

新版不读 Yjs，所以每篇缓存是不是最新只能看旁证（`legacy::Freshness`，和 P0-E 一致）：

| 类别 | 判断依据 | 算不算最新 |
| --- | --- | --- |
| `seed-only` | 没有任何 Yjs 行（从没打开过的素材笔记） | 算：缓存就是正文 |
| `creation-seed` | 只有 1 条 Yjs 更新、版本号 1、没有快照 | 算：创建时和缓存同一事务写 |
| `node-basis-current` | 章节、构想的字数依据是 `yjs` 且版本号等于当前版本 | 算 |
| `handoff` | 交接清单里这篇的版本号等于当前版本号，缓存的 SHA-256 等于清单记的 | 算 |
| `handoff-mismatch` | 版本号对得上，哈希对不上 | 不算：核对后缓存又被改过，不再退回别的规则 |
| `node-basis-behind` | 字数依据的版本号落后 | 不算：证明落后 |
| `unproven` | 创建后改过，又没有任何版本记录 | 不算：无法判断 |

注意不能拿缓存和 Yjs 的字节比：样书里一个字没改的章节，缓存和 Yjs 渲染也有 70 章字节不同（人物链接属性的顺序、`targetEndBlockId: null` 这类默认值），内容完全一样。

闸门（`gate::Gate`）的理由和作者的选择：

| 理由 | 什么时候 | 「仍然导入」要勾的 |
| --- | --- | --- |
| `no-handoff` | 没有交接清单，且有 `unproven` 的正文 | 无法证明的正文 |
| `unproven` / `stale` / `changed-after-handoff` | 有对应类别的正文（交接过的库不算回收站里的章和构想，2026-12-25） | 无法证明的正文 |
| `sync` | 同步有未解决的冲突、缺口或隔离对象 | 同步未停稳（单独一项） |

拦下时 `Gate` 里有：每篇被怀疑的正文（书、种类、旧文档 id、类别、标题）、各类别计数、旧版最后一版的下载页 `LAST_RELEASE_URL`（现在是仓库的 Releases 最新页，最后一个 0.1 标签发出后换成它的页面，M42）。界面文案只给了占位键（`gate::messages`，dr-i18n 还没建）：

| 键 | 意思 | 参数 |
| --- | --- | --- |
| `import.v1.blocked.title` | 有几篇正文可能少了最后几秒打的字 | |
| `import.v1.blocked.no_handoff` | 这个库没有用旧版最后一版打开过 | `{release_url}` |
| `import.v1.blocked.unproven` | 有几篇无法证明是最新，列在下面 | `{count}` |
| `import.v1.blocked.stale` | 有几章确定比作者写的旧 | `{count}` |
| `import.v1.blocked.changed_after_handoff` | 有几篇在交接核对后又被改过 | `{count}` |
| `import.v1.blocked.sync` | 同步还有没解决的冲突 | |
| `import.v1.blocked.get_last_release` | 怎么办：下载旧版最后一版，打开一次这个库再退出，然后重新导入 | `{release_url}` |
| `import.v1.action.download_last_release` | 按钮：去下载旧版最后一版 | |
| `import.v1.action.import_anyway` | 按钮：仍然导入（这几篇照缓存导入） | `{count}` |

## 书目文档：逐表怎么落

字段名以 [loro-schema.md](../loro-schema.md) v2 和 `dr-doc` 的写入器为准。时间：旧版的 ISO 文本换成秒（`time.rs`，带测试）。退役取值一律经 `dr_model::import_v1::legacy` 规整。

| 旧表 | 新版 | 不能照抄的地方 |
| --- | --- | --- |
| `project` | `meta`：书名、简介、创建时间、最近删除 | 字数目标、每日目标来自交接清单的 `books`（没有就用默认 120000 / 1500；0 是作者关掉的，保留）；项目设定、故事线模板来自 `entity_kv_entry` |
| `book_node` + `node_storyline_link` | `nodes` | 书序只写章节（构想身上的书序丢掉并计数）；构想分组只写构想；`is_primary` 成为 `primary_storyline`；字数各列是投影，不导 |
| `book_act`、`timeline_marker` | `acts`、`time_pins` | 原样 |
| `storylines` | `storylines` | 顺序：按旧的名次 `order_key` 生成分数索引位置键；`node_content_template_json` 成为 `chapter_template`（空的 `{}` 不写），同时写进模版文档 `template:storyline:<id>`（第六个里程碑） |
| `element_category` | `categories` | 字段模板来自 `entity_kv_entry`；`element_template_json` 原样存字符串，同时写进模版文档 `template:category:<id>`（第六个里程碑，和正文同一套映射） |
| `element` | `elements` | 别名来自 `aliases_json`；关系图里固定的位置来自交接清单 |
| `entity_kv_entry` | 各对象的键值列表、项目设定 | 没有顺序列：顺序取所属对象的 `*_kv_json` 投影（按键和值逐个对上，多出来的排后面）；条目 id 原样 |
| `entity_relation_type` + `…_endpoint_kind` | `relation_types` | 内置关系类型由创世写好，不再写；颜色来自交接清单 |
| `entity_relation` | `relations` | 种类 `library_item` → `material`；端点是被换了 id 的待办时跟着换；对称类型的两端按规范顺序存 |
| `plot_grid_*` | `plot_grids` | 行、列的 `position_key` 原样（坏的才整列重排） |
| `comment` | `comments` | 锚点见下；`anchor_json` 的 `selectedText` / `textAnchor.text` → `quote`，`blockSnapshots`（没有就用 v2 的 `blockText`）→ `snapshots`，`region` → `region`；`target_block_id` 是容器的改指第一段；正文是纯文字（见「待协调」4）；`copilot` 来源 → `api`，`copilot` 作者 → `ai`，`converted` → `resolved` |
| `comment_action` | 待办的 `agent_conversation` | 只留 `start_agent_task`；采纳 / 拒绝不导（计数） |
| `element_patch` | `patches` | 锚点同批注；`source_block_text` → `source_text`；正文纯文字；顺序按每个要素内的名次 |
| `library_item` | `materials` | `notes_json` 成为纯文字的描述；`external_url`、`preview_image_url` 自迁移 0011 起恒为空，不导；文本素材的 `body_json` 成为正文文档 |
| `material_folder`、`drift_group` | 两棵树 | 父级在前地建；父级不在或成环的挂到根上（计数）；构想分组的颜色、兄弟顺序按 `sort_order` |
| `agent_memory` | `memory` | 目标块是容器的改指第一段 |
| `writing_day` | `writing_days` | 设备键原样（旧值就是 `DeviceKey::from_installation_id` 的同一个摘要） |
| `project_asset` | `assets` + dr-store 资源文件 | 见「资源文件」 |

从正文生成的待办：元数据 `kind = todo-autoparse`（章节里的 `TODO:`，块是 `blockId`）、`kind = note-task`（素材笔记的任务行，块是任务项）换成 `CommentId::for_projection(种类, 文档, 块)`，写 `projection` / `projection_block`；任务项的块 ID 在新结构里是它那一段的块 ID。旧 id 不留。

## 正文：从编辑器 JSON 到 dr-doc 的段落

解析沿用 P0-E 的 `prose.rs`（`prose/pm.rs`）：一行一个叶子块，外面的容器记成路径。映射到 schema v2（`prose/plan.rs`）：

- 段落的块 ID 就是旧的块 ID（uuid 原样）。容器（引用、列表、列表项、任务项、提示框）在 v2 里只是段落属性，它们自己的块 ID 不是段落 ID：引用这些块的批注、人物链接的 `targetBlockId`、补丁、Project Memory 都改指容器的第一段（结束块指最后一段）；容器的第一段本身没有 ID 时，把容器的 ID 给它。
- 标题 H1/H2/H3、缩进、对齐、引用、分隔线、列表（种类 + 嵌套层级）、任务（勾选；链了待办的不存勾，只存 `todo`）、代码块（每行一段，第一段带原块 ID）、提示框，逐一对应 `BlockAttrs`。
- 行内：加粗、斜体、下划线、删除线、链接、高亮、行内代码、人物链接（每个目标一个键，可以重叠）。段内换行是 U+2028。
- 表格成为一个嵌入：格子是纯文字，格子里的几段用 U+2028 连起来；行列 id 是 `r0…`、`c0…`，位置键按顺序生成；嵌入 id 和段落 ID 都用表格的块 ID。素材嵌入成为素材嵌入。正文最后一段是嵌入时，后面补一个空段（dr-doc 的正文永远以普通段落结尾）。
- 写入只走 dr-doc 的类型化接口（`prose/write.rs`）：段落级的差分（相同的前缀、后缀不动，中间成对改写或插入删除），所以历史的每一版只多出它真正改了的那几段。

**怎么证明零差错**：(1) 存进去再读回来，逐段（块 ID、属性、每一段文字和它的标记、嵌入的内容）等于计划；(2) 读回来的段落导出成旧版 JSON（`prose/export.rs`，也是 M41「Loro → Manuscript」的起点）再导入一次，得到同一组段落；(3) 和 Yjs 真值比：真值经同一套映射得到的段落，和新库里读出来的完全一致（块 ID 只排除修复改过的）。五份库全部满足。

规整清单：每一处都计数，写进回执（每本书、每篇正文）。前五项是无损的记账，其余是和旧版不完全一样的地方，摘要里用大白话写给作者：

| 键 | 意思 | 五份库里出现 |
| --- | --- | --- |
| `container-id-remapped` | 容器的块 ID 不是段落 ID，引用改指它的段落 | 样书 34 |
| `container-id-on-paragraph` | 容器的第一段没有 ID，拿容器的 ID | 0 |
| `code-block-line` | 代码块按行拆成段 | 0 |
| `entity-link-block-remapped` | 人物链接的目标块是容器，改指它的段落 | 0 |
| `paragraph-after-final-embed` | 嵌入在最后，后面补空段 | 0 |
| `block-id-assigned`（正文回执） | 旧数据里没有块 ID 或重复，dr-doc 修复补上 | 轻量 172、重型 3343 |
| `list-item-extra-paragraph` | 一个列表项里有几段，新版每段一项 | 0 |
| `table-header-cell` / `table-cell-marks` / `table-cell-span` / `table-cell-paragraphs-joined` | 第一行以外或只占第一行一部分的表头格按普通格（第一行全是表头格的，2026-12-17 起导成表头行，不记）；格子里的格式、合并和列宽不保留；格子里几段合成一段 | 0 |
| `ordered-list-start` / `align-unsupported` / `heading-level-clamped` / `indent-clamped` | 编号起点、两端对齐、超范围的标题层级和缩进 | 0 |
| `unknown-inline:<类型>` / `unknown-mark:<类型>` / `unknown-block:<类型>` / `unknown-container:<类型>` | 新版不认识的节点和标记：行内对象从正文去掉、JSON 原样进回执；格式去掉、文字保留；块按普通段落 | 0 |
| `highlight-in-prose` / `code-in-prose` / `note-attribute-in-prose` | 笔记才有的格式出现在正文里（旧版不允许，不该出现） | 0 |
| `entity-link-same-target-overlap` | 同一目标两段范围不同的链接重叠，保留后一条 | 0 |
| `comment-body-formatting-kept-as-text` 等 | 批注、补丁、素材描述的格式按纯文字导入，原 JSON 进回执 | 0 |

## 锚点

照 P0-E（`anchors.rs`），只是换成在旧行上定位、再按计划换成新正文的位置：

| 旧数据 | 导入 |
| --- | --- |
| `anchor_json` v4 `textAnchor`、补丁的 `text_anchor_json` | 起止块 + UTF-16 偏移（硬换行不占位，表情占 2）+ 原文：先按偏移取、和原文比（跨块忽略空白），对不上在起始块里找离原偏移最近的同一段原文，还找不到退回整段；结果换成一对光标 |
| 只有 `target_block_ids_json` / `target_block_id` | 光标框住这些块；有块不在了就框住剩下的 |
| v1–v3 | 只留原文和快照（v1 的 ProseMirror 位置不可移植） |
| `region` | 原样，不涉及正文 |

光标用 `ProseView::anchor` 建，当场 `resolve` 回来核对范围；块已经不在、范围为空的不放光标，批注挂在对象上，卡片显示原文快照。从正文生成的待办不放光标：它的位置就是它的块。

## 历史快照

### 正文

`entity_snapshot_history` 每行有当时渲染好的预览（`content_json`），所以不读 `state_blob`。

- 一篇正文的各行按时间排好，逐版写进同一个 Loro 文档，提交时间用旧行的 `created_at`。
- 每版之后记下 frontiers，作为一个 `periodic` 历史点，时间用旧行的时间（毫秒）。
- 最后一版是当前正文，导入完再打一个 `import` 历史点。
- 预览为空的行跳过并计数（交接会补上预览，五份库里没有）。
- `verify_history` 时每一版都在脱离的副本上检出，和当时的预览逐段比对。

### 元数据（`meta.rs`）

旧行的 `meta_json` 是 0.1 快照服务存的「当时可恢复的字段」：

| 对象 | 字段 |
| --- | --- |
| 章节、构想 | 标题、梗概、状态 |
| 要素 | 名字、别名、梗概、分组、事实 |
| 故事线 | 名字、梗概、事实 |
| 分类 | 名字、模板字段 |
| 素材笔记 | 标题 |

这正是 dr-doc `metadata_fields` 规定的、按对象恢复时从书目文档读回的字段。新版恢复一个历史点，是在这个点的 `book_frontiers`（打点时书目文档的版本）上读这些字段。所以导入要让每个历史点的书目文档版本里，这个对象的字段正是旧行存的那份：

1. **起点**：书目文档的第一版里，所有对象都是现在的样子；只有带历史的对象，用它最早那一行的字段。
2. **逐行**：一本书所有正文的历史行按时间排在一起，每行一个小提交，时间用旧行的时间，只写这一行和上一个状态不同的字段。提交完先存进 dr-store，再给这篇正文打历史点：`label_at` 记下的书目文档版本，就是刚存进去的这一版。
3. **回到现在**：最后一个提交把这些对象的字段写回当前值。最终的书目文档和不带历史导入的完全一样（测试逐键比对；只有批注锚点的光标字节不同，因为正文多了历史版本、操作编号不同，光标指向的文字相同）。

几处取舍：

- **旧行没带的字段保持不变**，和 0.1 的恢复一样（`meta.x !== undefined` 才写）。早一些的 0.1 存的字段少。
- **事实的 ID**：`kvJson` 里的事实没有 ID，新版的有。旧行的每一条依次认领现在的条目：先找键和值都相同的，再找键相同的（同一条事实，值改过）。剩下的从「对象、键、第几次出现」算出一个确定的 ID，所以同一条只在历史里出现的事实，几行之间是同一个 ID。位置按旧行的顺序重新排。
- **对象已经不在**（旧行指向的对象在库里找不到）：不回放，记 `history-meta-entity-missing`。不会凭一行历史凭空建出一个对象。
- **重名不处理**：历史上的名字或别名可能和现在别的要素重名。书目文档的历史版本只是数据，恢复时由命令层照 0.1 的做法处理（名字冲突就保留现在的名字，只恢复别的字段）。
- **打点的代价**：每行历史一次 dr-store 追加、一次打点事务。样书「用旧」6 行，打点一共约 3 毫秒。如果 F2 给 `NewLabel` 加一个可选的「书目文档版本」，就能一次存完（待协调 2）。

### 保留

导入的历史点（包括 `import` 那个点）默认 `LabelRetention::Kept`：不参加修剪，也不会 30 天后被删。理由是作者可能几个月后才导入，照常修剪的话，早于 30 天的点一写进去就被删掉。`Options::history_retention = Thinned` 时照常修剪（测试证明：样书里的旧点马上被删，只剩 `import`）。回执的 `import_run.summary_json` 里记着这一次用的是哪种。这个设置只管存储层的标签；条目快照点（下一节）不分这两种，一律不修剪。

### 条目快照点（2026-11-21）

格式 5 的「历史快照」对话框经 `entry_snapshot.list` / `preview` / `restore` 读 `checkpoints:<书>` 里的清单，不读上面的标签，所以每一行有正文版本的历史再写一个条目快照点（`src/checkpoints.rs`，大白话的说明在页首「0.1 的历史快照进条目的『历史快照』」）。

- **什么时候写。** 书目文档整个存好以后（最后一版 `persist_at` 之后），按时间顺序，一行一个，写进书目之前就存好的那份 `checkpoints:<书>`（同一个导入对等方，一次提交，时间是 `final_ts`），再存一次。
- **清单（`Point`，格式 1）。** `id` = `import-v1:<旧行 id>`；`book`、`entry` = 这本书、这篇正文所属的条目；`ts` = 旧行的毫秒时间；`title` = 那一版书目里这个条目的标题；`reason` = `import`；`book_version` = 这一行的书目版本（回放时这一行的字段那一步，`replay_frontiers`；没有字段的行是它之前那一步），也就是 `label_at` 记的那一版；`bodies` = 这个条目在库里登记的每篇正文：这一行的正文在这一行的版本，别的在导入时的版本。`content_hash` 和 `checksum` 用 dr-workspace 的 `checkpoint_history_fingerprint`、`checkpoint_manifest_checksum` 算，算的时候文档是从库里读出来、检出到这些版本的，和预览加载的一样（预览就是在同样的文档上算一遍再比）。
- **种类和保留。** `import` 是 `entry_snapshot.create` 给 `Actor::Import` 存的点的名字（`Origin::Import`），对话框不显示种类。修剪只看 `periodic`、`close`（`snapshots.rs` 的 `is_automatic`），所以导入的点多旧都不会被修剪或删掉。没用 `periodic`：那样第一次自动捕获就会按「一天以前每天一个、30 天以前删掉」把它们删光。
- **和新版自己的点。** `entries_without_checkpoint`（后台补第一个点）不包括导入了历史的条目；`entries_due_for_capture`（退出时）拿现在的内容和最近一个点（按时间）比，变了才存，存的点时间是现在，排在导入的点上面；最近一行和现在内容指纹相同就不多存。
- **写不成点的行。** 记进回执 `historyWithoutCheckpoint`（行 id → 代码）并计数：`history-checkpoint-entry-missing`（那一版书目里没有这个条目）、`history-checkpoint-not-an-entry-body`（正文不是条目的正文）、`history-checkpoint-unreadable`（文档在那些版本上读不出来、算不出指纹）。数据库读写出错照旧让导入失败。合成库和真实 0.1 代码写出的库里一行都没有。
- **只计数的两种。** `history-checkpoint-place-gone`：点在那一版里的上级，导入完的书里没有了（要素的旧分组）；恢复时要素留在现在住的地方（2026-11-24 起，之前会被拒绝）。`history-checkpoint-differs`：导入自己核对时读回来不对。
- **导入自己的核对**（`Options::verify_history`）：从存好的文档读回每个点，`snapshots::checked_checkpoint`（dr-workspace 新加的公开函数，就是三个命令用的那套规则）验格式、书、条目、id、校验和、只含自己的正文，再和写的逐字段比；按清单的版本从库里加载，`checkpoint_history_matches` 成立；正文的段落和这一行预览规划出来的一样；回放了字段的行，`v3::holds` 在那一版成立。都对的数进 `historyCheckpointsChecked`。
- **丢失检查**多一行表 `entity_snapshot_history (checkpoint)`：每一行要么有一个站得住、时间对的点，要么是默认处理跳过的、或在 `historyWithoutCheckpoint` 里，不然点名。真值核对多 `historyRowsWithCheckpoints`，`m10-measure` 要求它等于 `historyRows`、`historyCheckpointsChecked` 等于 `historyCheckpoints`。
- **续传。** 停在写点之前，接着导时照常写；停在写完以后，接着导时同样的操作再写一遍，Loro 认出来什么都不加（测试比过文档的值和版本）。同一行永远是同一个 id，不会多一个点。
- **确定性。** 两个新库各导一遍同一个旧库，正文照旧逐字节相同，`checkpoints:<书>` 和书目文档一样不再逐字节相同：指纹里有条目的上级，书稿根、合成分组这些 id 是每个新库自己分配的（K3 起就这样，见上文「待协调」8 的单设备导入边界）。清单里除了指纹和校验和，每一项都相同。
- **标签照留。** 存储层的 `periodic`、`import` 标签照旧写：格式 5 的对话框不读它们，但它们不碍事，丢失检查和测量的老一行、历史回放的核对都在用，删掉要改的比留着多。

## 资源文件

旧路径 `<旧库根>/assets/<书>/<资源>/source.*`（路径段用 dr-store 同一套 0.1 规则清理），读出来核对 `project_asset.source_sha256` 和大小，对上才经 `Library::import_asset`（导入标记、原子写入、落盘）复制。找不到、对不上的不导，计数进回执和摘要。`display`、`thumbnail`：新版自己读得了的图片和 PDF 不搬，由新版做；新版自己解不开的图片（HEIC 等）连旧版的两份副本一起搬，见下一段。

2026-11-21（同日两步）：新版自己解不开的图片（HEIC、HEIF、AVIF，iPhone 照片多半是 HEIC；还有旧版收过的图标等）连同旧版留在旁边的两份副本一起搬，都不解码：

- **旧版留着什么。** 每个资源一个文件夹 `assets/<书>/<资源>/`：原件 `source.<按 MIME 定的扩展名>`，派生副本一律 JPEG、一律叫 `<变体>.jpg`。图片有 `display.jpg`（最长边 1600、质量 82）和 `thumbnail.jpg`（512、质量 72），HEIC / HEIF / AVIF 的由 ImageIO 或 WIC 做、别的由 `image` 做；PDF 只有 `thumbnail.jpg`（第一页，512）。从同步或书文件收到、旧版还没显示过的资源只有原件（`asset-store.service.ts`、`local-project-asset.service.ts`、`image_pipeline.rs`）。
- **搬哪些。** 只有 0.1 记录的 `kind` 是 `image`、`source_mime` 不是新版自己读得了的（PNG、JPEG、GIF、WebP、BMP、TIFF）时，才在原件复制之后把 `display.jpg`、`thumbnail.jpg` 存成这个资源的 `display`、`thumbnail` 变体（`dr-import-v1` 的 `copies` 模块、`run.rs` 的 `carry_copies`）；原件照旧是存着的那份，字节、`mime` 不变。新版自己读得了的图片和 PDF 不搬副本，新版自己做。接着导时，原件已在而副本没在的照样补搬。
- **怎么查。** 旧版的库里没有副本的哈希，所以每份副本查：是普通文件（不是文件夹、链接）、不超过 dr-store 给这个变体的上限（8 MiB、1 MiB）、以 JPEG 头开头且头里读得出尺寸、结尾有 JPEG 结束标记（截断的不要）；只读文件头和结尾，不解码。存进库里时 dr-store 记下它的 SHA-256 和尺寸。旧版文件夹只读不写（测试前后逐文件比哈希）。
- **回执。** `import_book.record_json` 每本书多两项：`assetCopiesCarried`（资源 id → 搬到的变体）和 `assetCopiesMissing`（资源 id → 变体 → 为什么没搬：`missing`、`not-a-file`、`too-large`、`not-jpeg`、`truncated`、`unreadable`）。给作者看的摘要不变。没搬到的由新版在第一次显示时用系统解码补做（素材库、查看器、条目的媒体模块；见 [M19「HEIC 与 AVIF」](m19-materials.md#heic-与-avif2026-11-21)）。
- **漏查。** `verify::check_catalog` 对原件已搬、该带副本的资源多记两行 `project_asset (display)`、`project_asset (thumbnail)`：库里有就是搬了，回执的 `assetCopiesMissing` 写了原因就是有记录地没搬，都不是就列为说不清的丢失。

测试：`tests/asset_copies.rs`（带两份副本的 HEIC 原样搬到、旧版文件夹不变、漏查干净；缺一份、截断一份的照记回执、漏查算有记录，回执里删掉原因后漏查点出这两行；PNG 旁边的副本不搬）；`src/copies.rs` 的单元测试（哪些图片要副本；缺、不是文件、太大、不是 JPEG、头里截断、数据里截断）。

## 写作日和设备

写作日的设备键原样搬。之后这台设备记的写作日要和旧版的记在同一个设备键下，所以导入时这台设备改用旧库的安装身份：

- **导进新库文件夹**（`run::import_with`，开发工具和测量用）：新版的设备目录里还没有身份时，用 `Device::adopt` 采用旧库根里那份（同一格式，只给本人读写，绝不覆盖已有的）。
- **导进 App 开着的库**（`run::import_into_library`）：App 打开库时已经有身份了（F7 在启动时就生成或读到），所以闸门放行之后，用 dr-store 新加的 `Library::adopt_installation_id` 换成旧库的：
  - 身份文件只在还是这台设备打开时那份的情况下才换（别的进程中途改过就不换，报错）；
  - `Device` 的克隆共用这个身份，库手里那份马上读到新的，写作日立刻记到旧版的设备键下；
  - 库里也记下新身份，下次打开不会当成「换了一台电脑」而换代；
  - 机器绑定不动，下次打开时 dr-store 自己把新身份绑到这台电脑。
- 两种情况都只换不覆盖格式；旧库没有身份文件、或者已经是同一个身份，就不动。失败只记日志、不中断导入。回执里记有没有认领，摘要也有这一项。
- **为什么是「换成旧的」而不是「把旧的写作日改成新键」**：导入写出的字节必须和设备无关（两台设备导入同一个旧库要得到同样的字节，见「待协调」8），所以只能让设备去迁就旧数据。
- **边界情况**：旧版每个库根各有一个安装身份（`legacy` 在数据目录本身，其他库在 `libraries/<id>/`）。新版一台设备只有一个身份，所以以最后导入的那个库为准；同一台电脑先后导入两个旧库时，前一个库的写作日从此算在「另一个设备」名下。每天的总字数照常相加，只是按设备分的时候分成两份。按账号分库（M35）时再看要不要每个库记自己的设备键（见「待协调」）。

## 帮手对话、本机状态和回执

回执在新库里（dr-store 迁移 `0001` 建的表，M10 经 `Library::local_transaction` 写）：

| 表 | 内容 |
| --- | --- |
| `import_run` | 每次导入一行：导入器版本、起止时间、旧库指纹和大小、导入前的迁移级别、闸门、作者勾了什么、历史点保不保留 |
| `import_book` | 每本书：状态、各表行数、规整计数、正文数、历史点、资源文件、待办换 id 的数量 |
| `import_doc` | 每篇正文：新旧文档 id、新鲜度、旧版本号、缓存的 SHA-256（多设备核对要用）、历史版本数、存得是否一致、往返是否一致、规整计数、去掉的行内对象 |
| `import_anchor` | 每个锚点：怎么找到的、是否成了光标 |
| `import_original` | 按纯文字导入的批注、补丁、素材描述的原 JSON，以及非内置关系类型的旧端点种类清单（`collection = "relation_types"`，`field = "source_kinds" \| "target_kinds"`） |

`<新库>/import-v1/receipt.sqlite` 存另外两类。它们是从暂存副本用 `ATTACH` 整表复制的，SQLite 不许在库的事务里 `ATTACH`，所以单独一个文件，等各自的模块接手：

| 表 | 内容 |
| --- | --- |
| `archive_agent_*` | 旧帮手对话的 8 张表，原样只读：对话、对话分支（2026-11-21 加的）、运行会话、轮次、消息、工具调用、工具结果（作者已定：能看能搜，不能接着聊；2026-11-21 起在 Agent 栏「历史」里，见 [m31「0.1 的旧对话」](m31-agent-panel.md#01-的旧对话2026-11-21)） |
| `local_*`、`local_setting` | 本机状态原样：MCP 扩展配置、工作记忆、`library_state`（内置样书标记、交接清单）、Markdown 文件夹台账；交接导出的 WebView 设置 |
| `carried` | 2026-11-21 起：这台设备的 0.1 设置、快捷键和每本书的工作记忆各自的去向（见「0.1 的设置、快捷键和工作记忆」） |

Agent 的结算记录、读取回执、检查点、事件流、长任务状态留在旧库（作者已定）。`summary.md` 是给作者看的中文摘要（书名、导入了多少、哪几篇无法证明、哪些地方和旧版不完全一样），以后由界面按作者的语言显示。

## 旧版交接补上的按书数据

`src/renderer/services/v2-handoff/books.ts`（测试 `books.test.ts`，集成测试加了一例），清单格式见 [docs/v2-handoff.md](../../v2-handoff.md)：

```json
"books": { "<书 id>": { "wordTarget": 80000, "dailyWordTarget": 0,
  "relationTypeColors": { "<关系类型 id>": "#aabbcc" },
  "elementPins": { "<要素 id>": [12.5, -40] } } }
```

- 字数目标和每日目标从 `writing-stats-storage` 按 store 自己的迁移读（以前完全没导出）；关系类型颜色只认 v2 格式（和 `useEdgeKindMeta` 一样）；固定位置只取 `pins`，不取模拟算出来的位置和视图模式（那些是本机布局）。
- 只写这个库 `project` 表里的书（WebView 存储是全应用共用的，账号库也共用）；读不到存储时沿用上一次的。
- 还在 `version: 1` 里，是加出来的一节；没有这一节的旧清单，导入器从原始设置里读颜色和固定位置（`handoff::books_from_settings`）。

## 导入界面（`dr-view-import`）

### 怎么走

| 时候 | 作者看到的 | 能做的 |
| --- | --- | --- |
| 这台设备第一次显示「全部项目」（上面没有首次引导），本机找到了旧库（2026-11-20，见最上面「第一次打开时自己弹出」） | 下一行的对话框，自己弹出来，只这一次 | 同下一行 |
| 点书架左栏「导入 · Drifting 0.1」，本机找到了旧库 | 对话框「导入」：每个本机库一行（「本地」、文件夹名、数据库多久以前改过），下面「选择文件夹」「取消」 | 点一行就导它；「选择文件夹」弹系统面板；「取消」、Esc、点外面关掉 |
| 本机没找到旧库，或点了「选择文件夹」 | 系统的选文件夹面板，按钮是「选择文件夹」 | 选一个文件夹；取消就什么都不发生 |
| 拷贝、检查、写书、建索引 | 对话框「导入」：眉题「Drifting 0.1」、副标题是选的文件夹名；一行写正在导的书名和「第几 / 共几本」（不在某本书里时写「处理中…」），一条进度条，底下「正在导入」和百分比，右边「取消」 | 「取消」：按钮转圈、状态变成「正在停止…」，这本书写完就停（还没开始写书就直接关掉，什么都不写）。Esc、点外面不关 |
| 闸门拦下 | 同一个对话框：拦下的原因、按书分组的几篇（类别 + 标题，太多时可以滚动）、怎么办、去下载旧版最后一版的按钮 | 「取消」（或 Esc、点外面）：什么都没写；「仍然导入」：照缓存再导一次 |
| 导完（或取消后停下） | 「N 本 · 多少字」，每本书一行：书名、字数、状态（已导入 / 已取消。/ 没导完、下次接着导 / 以前导过 / 库里已有）；取消后停下的（2026-12-29）：写完的那几本说「已写好」，不说「已导入」，它们还没进「全部项目」；第一行换成「已写好的项目要等其余的也导完，才会出现在「全部项目」里。」；照缓存导入的篇数和没导的账号库（有才写）；再下面一行「有 N 处和旧版不完全一样」（有才写，2026-11-21，见下面「导完时说哪些和旧版不完全一样」） | 点那一行：按书展开、再点收起；「完成」、Esc 或点外面关掉。取消后停下的多一个「接着导入」；点「完成」关掉时，铃铛里马上有没导完的那条提醒 |
| 出错 | 「无法导入」，正文是导入器给的原因 | 「关闭」 |
| 启动时，回执里有没导完的书 | 通知中心里每本一条：来源「导入」、「《书名》没导完」（整个资料库没导完时是「旧版的资料库还没导完。」）、按钮「接着导入」 | 「接着导入」：再导那本书来自的旧库（旧库搬走了就先列本机旧库或弹面板）；书导完，这条消失。✕ 删掉这条 |

- **只走一次。** 对话框开着时再点入口什么都不做；一次只能有一个导入。
- **对话框浮在整个窗口上**（dr-ui 的 `Dialog`，书架上的对话框也是它）。它是外壳的模态对话框（F6 第五轮起走 `dr_shell::dialogs::show` / `hide`，和 F7 的反馈同一套；第五个里程碑起用 `show_in`，画在作者开始导入的那个窗口里），书架和书里都画；没有导入时什么都不画，开着时工作区的快捷键停。打开时拿走焦点，关掉时还给原来的地方。
- **在哪个库里导**：App 开着的那个（F3 的 `Services.library`）。导入在名为 `legacy-import` 的线程上跑；进度一批一批送到界面，界面只留最新的一个、每批重画一次。导入线程意外结束（崩溃）时，显示出错对话框，原因写 `the import stopped unexpectedly`。
- **字数**：摘要里的字数在导入线程上用书架自己的读法（`ShelfData::load`）读，所以和书架上的数一样。
- **原库只读、不动**：界面不碰旧库，导入照旧在新库旁边的副本上读。
- **安装身份**：闸门放行后，App 的设备改用旧库的安装身份（见「写作日和设备」）。
- **本机的旧库在哪**（`dr_view_import::v1_data_dir`），照旧版 `data_paths.rs` 的 `base_local_root`：
  - 设了 `DRIFTING_APP_DATA_DIR`（旧版开发时用的同一个变量）就用它；测试和调试桥验收把它指到合成库；
  - 否则，正式版身份用自己的数据文件夹（`AppDirs::for_identity(RELEASE).data`，和旧版是同一个文件夹）；
  - 开发版没有对应的旧版，不去看正式版的文件夹：找不到，就直接弹系统面板。
  
  找到以后用 `locate::discover` 读登记表，只看文件在不在、改过的时间，不打开旧库的数据库（打开会在旁边留下 `-wal`、`-shm`）。列出的是本机库（没认领的或认领为本机的 `legacy`，以及 `local`）；登录时最前面再加 0.1 里同一个账号的库（见「登录状态下导入」）。不列的账号库记进摘要。
- **退出 App**：`dr_view_import::init` 登记了一个退出钩子（`LegacyImport::stop_for_quit`），见「流程 → 进度」里的取消。

### 导完时说哪些和旧版不完全一样（2026-11-21，作者定六甲、七甲）

**作者定的。** 2026-11-21 退役前空白原型的第三页，作者回「都按推荐做」：六选甲（计数那几行下面多一行总数，点了按书展开），七选甲（那一行说「有 N 处和旧版不完全一样」），规则没管到的 11–13 条也照推荐。

- **原来。** 导入器早就把这些写进回执目录的 `summary.md`，可导完的对话框只说「N 本 · 多少字」、每本书一行、照缓存导入几篇和没导的账号库，作者不打开那个文件就不知道少了什么。
- **现在。** 照缓存、账号库那两行下面多一行，样子和它们一样：「有 N 处和旧版不完全一样」，末尾一个三角（不写「展开」）。N 是 0 就没有这一行。点一下按书展开：书名下面一句一句，说法和 `summary.md` 一样（只有两句不同，见下面「作者 2026-11-21 定的三处」），导入器数了个数的句子右边写「N 处」（「处」是素材库现成的 `v5Files.usageCount`）；一本书有素材那几行时，它们上面是 `summary.md` 那一块的小标题「旧版素材里没有带过来的」（浅一号的字，没有素材行就没有）。再点收起。列表比较长时在对话框里自己滚，和闸门、书的列表一样高（232 像素）。这一行对读屏是一个按钮，名字就是这句话，带展开状态；展开后书名和每一句也是读屏读得到的标签，句子连着它的「N 处」一起读。
- **算哪些（规则 11）。** `summary.md` 里说「和旧版不一样」的都算，每本书照文件里的顺序：
  1. 资源文件：「有 N 个资源文件找不到、M 个和记录的哈希对不上，没有导入。」，算 N+M 处，句子自己带数字，右边不再写；
  2. 导入的默认处理（「旧库里新版不能照原样收下的地方，导入替你这样处理了」，见上文「默认处理」），每个代码一句、带个数；
  3. 「和旧版不完全一样的地方」，每种一句、带个数；
  4. 「旧版素材里没有带过来的」，每个素材或素材夹一句，算一处，不写个数。
  
  原型画的时候 `summary.md` 还没有第 2 块（默认处理同一天早上才合进来），原型上写的是「三块都算」；第 2 块也是新版没照原样收下的东西，监管会话交代算进去，就一起算。合进同一个文件夹的第二个素材（「合并为同一个文件的旧版素材」）带过来了，不算；锚住的段落不在了的批注（「有 N 条批注或补丁锚住的段落已经不在」）在原型说的三块外面，也没算。说法一样的几行（比如「标题层级或缩进超出范围」的两个代码）在对话框里合成一句、个数相加；素材一行一个，同名也不合。总数等于展开后所有数字加起来（素材一行一处）。
- **数从哪来。** 每本书导完时记进回执的那一条（`import_book` 的 `record_json`，`receipt::BookRecord`），由 `receipt::differences` 一行一行读出来；`summary.md` 用同一套句子，所以两边的行和数永远一样（说法只差那两句的对话框版本）。导入的线程把它放进 `Done` 每本书的 `differences`，不重新推算。
- **句子在哪（规则 12）。** 原来写在 `receipt.rs` 的 `explain`、`adjusted` 和素材那几行里，只有中文；现在都进了 `dr-i18n/own/<语言>.json` 的 `import.v1.differences`（九种语言），`receipt::lossy_sentence` / `default_sentence` 把代码对到键。简体中文就是原来那些字；繁体照台湾用词（批注叫註解、分类叫類目、模板叫範本）；别的语言是各自已有说法下的简短直译。新版建出来的层级名「要素」「未分类」「幕」在书里本来就是中文，各语言的句子里照原名写。退役的 Copilot 那一句，名字不进语言表（`xtask` 的 `retired` 门只让导入器自己的几个文件提它），表里写 `{{product}}`，由 `receipt.rs` 填进去，出来的字和原来一样。导入的默认处理每个代码都有自己的一句（`defaults::CODES`），有测试盯着：源码里记了一个新代码而这里没有，或者有代码没有句子，测试就失败；万一回执里出现这一版不认识的代码，照原来的做法说「照原样导入，记在回执里」并照样计数。
- **`summary.md` 还是中文。** 它在导入的线程上、在书库旁边写，跟界面语言无关，今天就是这样，没改；那些句子现在从简体中文的语言表里取，内容逐字没变（拿覆盖每一句的回执比过改前改后的文件，一个字节不差）。
- **关掉以后（规则 13）。** 不另做入口：通知中心、菜单里都没有。`summary.md` 照旧在回执目录里。
- **新的字。** 第一版只有那一行，九种语言（英文「N places aren't quite the same as in 0.1」），其余都是从 `receipt.rs` 搬进语言表的原句。2026-11-21 作者定的三处又加了两种关系的两句、两句的对话框版本，小标题是从 `receipt.rs` 搬进语言表的原句。
- **真窗口。** `crates/dr-cli/scenarios/import-differences.json`（157 步，副屏、场景自己的合成 profile）：合成 0.1 库 `sample-v3-differences`（两本书，`build_differences`；作者定那三处以后多了一张没有文件的图和指向它的链接、一条状态和勾选不一致的清单待办、两条两头是同一个要素和一头不在的关系）从书架的「导入 · Drifting 0.1」走普通对话框导四次，中文浅色、中文深色、英文浅色、英文深色。每次：状态里总数 24、两本书 21 和 3、列表收着；读屏的树里有一个按钮，名字正好是「有 24 处和旧版不完全一样」（英文那句），按下展开，按钮名字不变，表格那一句连着「1 处」能读到；小标题两个（两本书都有素材行）；那两句是去掉「逐条列在下方」的说法连着「1 处」，整个列表里没有「逐条列在下方」（英文没有「listed below」）；两种关系的句子连着「1 处」；列表滚到中间、再滚到最后一行，再按收起，「完成」关掉。2026-11-21 全过、0 步待定。截图只作记录，没进仓库。照原型做时改了一处：原型展开的列表没有上下两条发丝线，真窗口里列表滚动时字在边上被切断、像画坏了，就照对话框里书的列表和闸门的列表加了。
- **作者 2026-11-21 定的三处**（第一版交回时列成待定、各带建议，作者回「必须。都按照你的建议。」）：
  1. **两种关系有了句子。** 默认处理那一轮让导入把「两头是同一个东西」和「一头已经不在」的关系去掉并记下（`relation-self-end-dropped`、`relation-missing-entry-dropped`，上文「逐条」表 `invalid-or-duplicate-source-relation`），原来 `explain` 没给句子，`summary.md` 不提、对话框也不算。现在是「两头是同一个对象的关系没有导入」「一头已不存在的关系没有导入」（九种语言），在「和旧版不完全一样的地方」里，和别的关系那几句一样计数。`summary.md` 只是出现这两种时多这两行，没有它们的回执写出来的文件和以前一个字节不差（拿第一次比对用的那张回执再比过）。测试不留例外：书目里每个丢关系的代码（`book.rs` 里的 `relation-…-dropped`）都要有句子。
  2. **素材那几行上面有小标题。** 对话框里一本书有素材那几行时，上面照搬 `summary.md` 那一块的小标题「旧版素材里没有带过来的」：同一个键（`import.v1.differences.materials_heading`），`summary.md` 在后面加冒号。总数和每行的数都不变。
  3. **两句去掉「逐条列在下方」。** 「正文中指向图片或 PDF 素材的链接……」「清单项关联的待办状态……」两句在 `summary.md` 里后面真有明细，照旧说「，逐条列在下方」；对话框里下面没有明细，说的是去掉这一截的句子。做成这两句在语言表里的对话框版本（`import.v1.differences.lossy_dialog`，九种语言，每种都是原句去掉最后那一截、别的一字不动，测试逐种语言核对），不是在代码里截字。

### 文案

旧版九种语言里现成的，照搬（`dr-i18n/keys.txt` 第三个里程碑加了 8 个键，第四个又加了 2 个）：

| 用在哪 | 键 | 中文 |
| --- | --- | --- |
| 对话框标题 | `userMenu.import` | 导入 |
| 眉题 | 不翻译（和书架入口一样） | Drifting 0.1 |
| 选文件夹面板的按钮 | `importDialog.chooseFolder` | 选择文件夹 |
| 进度：第几本 | `projectPicker.projectCount` | {{filtered}} / {{total}} 本 |
| 进度：不在某本书里时 | `common.processing` | 处理中… |
| 进度的状态 | `projectPicker.desk.importing` | 正在导入 |
| 被拦正文的类别 | `projectHome.create.kinds.*` | 章节 / 构想 / 要素 / 故事线 / 类目 / 素材 |
| 没有标题、书名时 | `common.untitled` | 未命名 |
| 按钮 | `common.cancel`、`common.close`、`importDialog.summary.done` | 取消、关闭、完成 |
| 摘要的总数 | `projectPicker.rail.library` | {{count}} 本 · {{words}}字 |
| 每本书的字数、状态 | `common.wordsCount`、`importDialog.status.committed` | {{count}} 字、已导入 |
| 出错的标题 | `projectPicker.bookTransfer.importFailedTitle` | 无法导入 |
| 本机旧库那一行 | `common.local`；改过的时间用通知中心的写法（`dr_shell::notifications::ago`） | 本地；3 分钟前 |
| 按了取消以后的状态 | `agentPanel.pending.cancelling` | 正在停止… |
| 没开始就取消了的书 | `settings.hosted.connect_errors.cancelled` | 已取消。 |

提醒的来源名用旧版的 `userMenu.import`（导入）。

旧版没有的 16 句（前 14 句的键和意思见「待协调」第 13 条）是新版自己的文案，在 `next/crates/dr-i18n/own/` 里，九种语言齐全，`copy.rs` 用 `t` / `tp` 取（有数字的按复数规则选）：前 13 句是 F6 第五轮写的，第 14 句「没导完，下次接着导」是第十一批整合时补的。第五个里程碑加了提醒的两句，九种语言：`import.v1.notice.unfinished`「《{{name}}》没导完」和 `import.v1.notice.carry_on`「接着导入」（书名的引号照各语言旧版文案的习惯：英文和韩文 “”、日文「」、德文 „“、法文 « »）。作者定闸门时亲口定的按钮名「仍然导入」（D5）照旧。出错时的正文是导入器自己的错误信息（英文，和旧版「无法导入文件：{{error}}」一样直接给原因）。

### 截图

`cargo run -p dr-view-import --features capture --example import-capture -- --fixtures <P0-E 测试库目录> --capture ../docs/rust-rewrite/modules`：GPUI 离屏画（真的 macOS 排字和 Metal），1280×800，新库是临时的空库，旧库是 P0-E 的合成测试库（`sample`、`sample-stale`，见下文「测试数据」），按旧版的目录结构摆在临时文件夹里。进度一张停在一次真实导入记下的某个回报上（导入太快，抓不到半路）。

| | 浅色 | 深色 |
| --- | --- | --- |
| 闸门（「用旧」样书：7 篇，两本书） | [import-gate-light](m10/import-gate-light.png) | [import-gate-dark](m10/import-gate-dark.png) |
| 进度 | [import-progress-light](m10/import-progress-light.png) | [import-progress-dark](m10/import-progress-dark.png) |
| 仍然导入后的摘要 | [import-done-light](m10/import-done-light.png) | [import-done-dark](m10/import-done-dark.png) |
| 导完的书架 | [import-shelf-light](m10/import-shelf-light.png) | [import-shelf-dark](m10/import-shelf-dark.png) |
| 选了没有旧库的文件夹 | [import-failed-light](m10/import-failed-light.png) | [import-failed-dark](m10/import-failed-dark.png) |
| 本机找到的旧库 | [import-list-light](m10/import-list-light.png) | [import-list-dark](m10/import-list-dark.png) |
| 按了取消，等这本书写完 | [import-stopping-light](m10/import-stopping-light.png) | [import-stopping-dark](m10/import-stopping-dark.png) |
| 闸门，英文界面（类别不折行） | [import-gate-en-light](m10/import-gate-en-light.png) | |

### 真窗口验收（调试桥）

2026-11-08，F8 的调试桥（`cargo xtask dev --instance m10ui --debug-bridge`，再用 `cargo drifting app …` 派发动作、点、截图），开发版、单独的 profile（`<worktree>-m10ui`，数据在它自己的文件夹里，验收完删掉）。`DRIFTING_APP_DATA_DIR` 指向临时目录里按旧版规则摆好的合成数据目录：`legacy` 是「用旧」样书，`libraries/local` 是重型合成库，数据目录里放了一个合成的安装身份。系统语言是英文，所以界面是旧版的英文文案。没碰作者的库。

1. 派发 `shelf::ImportLegacyLibrary`：列出两个本机库，没弹面板（[real-window-list](m10/real-window-list.png)）。
2. 点重型库：进度出来，书名、「1 / 1 books」、百分比、「Cancel」。
3. 导到 26 % 时 `app quit`：退出钩子先请导入写完这本书，调试版 3 秒写不完，于是立刻停下；回执里这本书记 `importing`，导入记录照常写完，App 随后退出（从按退出到进程结束约 7 秒，调试版）。
4. 重开 App，再点重型库：
   - 一开始就按「Cancel」（还在拷贝旧库）：对话框直接关掉，什么都没写，书架上没有半本书；
   - 再来一次，进到写书以后按「Cancel」：按钮转圈、状态「Stopping…」（[real-window-stopping](m10/real-window-stopping.png)），这本书写完才停。它是第 3 步被打断的那本，这次接着导完了，摘要和书架上的字数一样。
5. 点「用旧」样书：闸门列出 7 篇。**发现英文的「Chapter」「Element」在 44 像素宽的类别列里折成两行**，已改成至少 44 像素、不折行（离屏截图 [import-gate-en-light](m10/import-gate-en-light.png) 是修好以后的）。点「仍然导入」：两本书导入，摘要写照缓存导入 7 篇（[real-window-done](m10/real-window-done.png)）。profile 的身份文件换成了合成库的安装身份，即认领了。
6. Esc 关掉摘要，书架上三本书；`app quit` 正常退出（没有导入在跑，3 秒内）。

### 改到的别处

- `dr-shell`：不用改（F6 第五轮起导入走外壳的 `dialogs::show` / `hide`；原来的 `pages::add_layer` 和两处 `render` 里的那一行已删）。选文件夹时对话框不画，所以 `flow.rs` 里选完文件夹、线程意外结束这两处回调用开始时的窗口（`AsyncWindowContext::update`），不用 `update_in`（它要实体上次画在哪个窗口）。
- `dr-view-shelf`：删掉书架根上接 `ImportLegacyLibrary` 的那行调试日志。它不放行，动作到不了 `cx.on_action`。
- `app/drifting`：`main.rs` 一行 `dr_view_import::init(cx)`，`Cargo.toml` 一行依赖。
- `dr-shell`（第五个里程碑，请 F6 审，待协调 20）：
  - 通知可以带一个按钮（`notifications::NoticeAction`、`Notifications::post_with`）：通知中心在那条的文字下面画一个小的文字按钮，点了在当时的窗口里跑发通知的人给的回调；来源多了 `Source::Import`（「导入」）；
  - `workspace::with_workspace` 先找活跃窗口（`active_workspace`），新加 `with_workspace_in(window, …)`；
  - `dialogs::show_in(window, …)`，`dialogs::hide` 在所有工作区窗口里找要关的那个。
- `dr-index`（第六个里程碑，请审，待协调 21）：`TextDeriver::derive` 对不是书的正文的文档（书目文档、模版）都记一份空索引，模版的字不再算进全书字数、不进搜索；`tests/m10.rs` 跟着改成 9 篇、模版字数为 0、搜不到模版里的字。
- `dr-import-v1`（第五个里程碑）：`receipt::RunStart` 加了旧库的位置，`begin_run` 把它写进 `summary_json` 的 `source`，结束时用 `json_patch` 合进去、不覆盖；新加 `receipt::unfinished`（这台设备上「还在导」、没有「已导入」的书，带旧库位置）。
- `dr-store`（第四个里程碑，请 F2 审）：`Device` 的安装身份改成克隆共用、可以换（`Device::take_over`，`installation_id()` 改成返回 `String`），`Library::adopt_installation_id`；`check_device` 跟着改了两行。测试：`identity.rs` 一个、`tests/device.rs` 一个。

## AL 导入后的「自动链接」（2026-11-24）

- 0.1 里自动链接的照 0.1 自己的规则开着：每个要素（名字和别名）、每章和每条构想（标题，`entity-link-names.ts` 的书节点），在 `dr-samples` 的 `put_element`、`node_fields` 写 `auto_link`；别的条目（根、分类、要素分组、故事线、「未归属」、幕和合成的幕条目、「文本素材」和它下面的笔记与文件夹）关着。续导回放元数据时 `Entries::put` 先把开关清掉，再按种类写，结果确定。
- 指向要素、章、构想的 0.1 链接当自动的（不带 `manual`），它们的条目开着，照旧显示。指向笔记（0.1 的文本素材）、故事线、分类的链接，0.1 从来不会自动链，必定是作者 @ 出来的，导入时记成手动的（`manual: true`，`prose/plan.rs` 的 `entity_link_v3` → `picked_in_0_1`），所以它们的条目开关关着也照常显示（2026-11-24 协调者补定）。导入里会带链接的只有正文（各条目的正文、表格格子、0.1 历史版本），都走 `plan_v3`；批注里的链接是投影 TODO 从它那一行带来的（跟着正文的手动标记），别的批注在 0.1 是纯文字、导入时按名字配的是自动链接；关系描述在 0.1 是纯文字，导入不配链接。规范往返（`export_v3` → `plan_v3`）把 `manual` 写进 `entityLink` 的属性，往返照样相等。回执不按种类数链接，没有要改的数字。
- 导入校验不再拒绝重名：0.1 允许章名和要素名、两章同名，导入后它们都开着，读的时候照合并后的规则让先建的那个配名字（`resolve_autolink_name_conflicts`）。示例书另外检查名字不重（`validate_names`），并且照写书模板关掉章和构想（`samples.rs`）。
- 永久测试 `dr-import-v1/tests/v3_import.rs` 的 `imported_entries_keep_linking_as_0_1_linked_them`：用现成夹具，正文、表格格子和笔记清单项投影出的 TODO 里，指向笔记、故事线、分类的链接带手动标记、照常显示（总开关关着也显示），指向要素、章、构想的不带；源库的字节和修改时间不变。

## 挨得太近的章：刻度拉开（2026-12-28）

- 0.1 让一条故事线上的章叠在一起，这边一条泳道上的卡片不叠（`VIEW-LANE-CARDS-APART`，`kernel-v5.md` 第 4 节「视图：刻度」）。导入时按位置从左到右走一遍（`dr_model::v3::open_timeline_scale`，在 `dr-samples` 的 `sync_catalog_with_relation_times` 里）：一张卡会压到它某条故事线上的前一张时，从它起整条刻度往后挪够为止，后面别的故事线上的卡、时间钉和幕跟着挪同样多。章和章、章和钉子的先后都不变；同一条故事线上位置相同的两章，前后按 id。
- 没有叠的书，每个位置照抄。没有叙事位置的章和没有章的幕照旧排在刻度末尾，末尾从拉开以后的算。
- 历史版本各自照自己那时候的位置拉开。映射的指纹加了 `timeline-cards-apart-v1`，旧映射留下的半程导入不接着用。
- 导入校验（`dr_samples::v3::validate`）加一条：每个视图的泳道里没有重叠。
- 测试：`dr-import-v1/tests/v3_import.rs` 的 `a_crowded_storyline_opens_the_scale_for_everything_after_it`、`a_timeline_without_crowding_comes_over_as_it_was`。

## 测试数据（可重复的生成步骤）

全是合成数据，生成在会话的临时目录，不进仓库；**不读也不拷作者的真实库**。阶段 7 冻结测试库时，照下面再跑一遍，把五份库作为发布附件、在测试里钉住 SHA-256。

```bash
# 在 worktree 根目录。合成库（无窗口）：
./node_modules/.bin/tsx --conditions=import src/dev-cli/seed-main.ts --db <dir>/lite/drifting-library.db --preset lite --app-local-data <dir>/lite/app-local-data
./node_modules/.bin/tsx --conditions=import src/dev-cli/seed-main.ts --db <dir>/stress/drifting-library.db --preset stress --app-local-data <dir>/stress/app-local-data
# 样书、「用旧」、「交接过」，以及五份库的 Yjs 真值和清单：
DRIFTING_M10_FIXTURE_DIR=<dir> ./node_modules/.bin/vitest run src/renderer/services/v2-handoff/m10-fixtures.test.ts
```

`m10-fixtures.test.ts` 不设环境变量时跳过。它写出 `sample`（两本内置样书，和首次启动一样，插图带真实字节）、`sample-stale`（在 7 篇正文的 Yjs 里追加字不誊缓存，两篇各 3 行历史快照，没有交接）、`sample-handoff`（再放进按书设置、跑一次真实的交接）、`sample-wide-one-pass` 和 `sample-wide`（2026-11-21：删掉的章和要素、带优先级的待办、带格式的批注、端点是文件和待办的关系、带格式表格的笔记、PDF／AVIF／HEIC、两台设备的写作日、Markdown 文件夹台账、工作记忆、42 行没预览的历史快照，跑一次／两次交接，见上文「对着 0.1 的真实输出重测」），每份库一个 `truth/<名字>.jsonl`（每篇正文的 Yjs 渲染、每行历史快照从 `state_blob` 的渲染）和 `manifest.json`。先生成好 `lite` 时它还摆出 `accounts/`（0.1 的数据目录：登记表、本机库、账号库）。书和库的 id 每次生成都不同，以清单为准。

```bash
cd next
cargo run --release -p dr-import-v1 --example m10-measure -- <dir> --milestone m10-m4 --write
```

`m10-measure` 对清单里每份库在子进程里导入一遍（峰值内存按库算），先不勾「仍然导入」，被拦了再勾着导一遍；然后和真值核对，再查索引，再跑丢失检查（`verify::check_catalog`）。闸门拦下的必须正好是生成器留在 Yjs 后面的那几篇；清单写了 `expectRefusal` 的库必须正好因为那几条被拒；带 `registry` 的库照登记表核对主人和位置。契约有一条不成立就报错，不写证据；成立时写 `docs/rust-rewrite/acceptance/<里程碑>-import.json`（不加 `--write` 只打印）。新证据写好后删掉上一份。

## 测试与证据

在 `next/` 下：

```bash
cargo test -p dr-import-v1 -p dr-view-import --locked
cargo clippy -p dr-import-v1 -p dr-view-import --all-targets --locked -- -D warnings
cargo xtask check
```

| 测试 | 内容 |
| --- | --- |
| 单元测试（41） | 迁移的前缀规则和补齐、登记表规则、作者选的文件夹认成哪个库（数据目录、库根、`databases` 文件夹、只有账号库时拒绝）、暂存副本不动原库、时间解析、交接清单（含旧格式退回原始设置）、闸门、编辑器 JSON 的解析和映射、写入后读回和多版本检出、往返、锚点（UTF-16、硬换行、容器块、找回和退回）、键值顺序、树的孤儿和环、100 张表和已发布迁移建出的表完全一致；进度只增不减、到 100 %；快照元数据的读法、事实的 ID 在几行之间不变 |
| `tests/import.rs`（15） | 用已发布迁移和纯 SQL 建一个合成 0.1 库（不需要 Node、不需要 Yjs），整本导入真实的 dr-store 再用 dr-doc 读回：每个集合的字段、锚点解析出的原文、待办换 id 和关系跟着换、历史点的时间和检出、各历史点上书目文档里的标题 / 梗概 / 别名 / 分组 / 事实、资源文件字节、安装身份、库里的回执和旁边的存档；没交接时闸门拦住、勾了才导；同一本书不导第二次；两次导入写出的字节完全一样；旧迁移级别的库在副本上补齐、原库不变；进度的步骤和计数；导入后的索引（字数、大纲、搜索）；回放历史后书目文档和不带历史导入的一样；历史点照常修剪的选项；中途打断后接着导（不多打历史点、资源文件不重复）；回执记下旧库位置，`receipt::unfinished` 列出没导完的书、接着导完后为空；库里已有、本机没有回执的书不动；导入写进一个开着的库（带 dr-index 的派生器，和 App 一样）：被闸门拦下时什么都不留，导完库还开着、索引都是新的、再导一次不动那本书；闸门列出的每篇带书名、分得清章节和构想；App 的设备（带 F7 的身份打开的库）导入时认领旧版身份，写作日键马上换成旧版的，重开库不换代；取消：开始前取消什么都不写，写第一本时请求「写完再停」则第二本记 `cancelled`、之后再导能导进来；正文写到一半立刻停，书目文档还没写、那本记 `importing`，再导一次的书目文档和一次导完的完全一样；（第六个里程碑）合成库的分类和故事线各带一份旧模版：书目文档上的旧字段原样，两份模版文档已登记，读出来是 H1「外貌」+ 带人物链接的「像阿Q那样」、H2「开端」+ 加粗的「冲突：」，回执记 2 份 |
| `dr-view-import`：单元测试（1）和 `tests/import.rs`（8） | 占位文案的键都在 `import.v1.` 下、不重复，只有「仍然导入」在简体中文里有字。GPUI 测试平台上，外壳 + 书架 + 真的库（F3 经 dr-store 和 dr-index），旧库是上面那个合成库：书架入口派发动作 → 弹出只能选一个文件夹的面板 → 导入 → 摘要里的书和字数和书架上一致、索引不落后、经 F3 在那个分类里新建一个要素，正文照导入的要素模版开头（H1「外貌」、「像阿Q那样」）、旧库文件的哈希和修改时间不变 → Esc 关掉 → 同一个库再导，书标「这台设备导过」；没交接时闸门拦下、库里什么都没写、旁边也没留文件夹，列出的两篇都带书名 → Esc 取消，库还是空的 → 再导、「仍然导入」→ 摘要写「2 篇照缓存导入」、书上了书架；选了没有旧库的文件夹报错，Esc 关掉；选文件夹时取消，什么都不打开；本机旧库列出来（不弹面板），Esc 关掉，从列表里「选择文件夹」弹面板，点一行导入、设备认领了旧版身份；按「取消」后不会留下半本书（库里的书目文档数等于导入的书数）；退出钩子先停下导入，回执里没有 `importing`；（第五个里程碑）库里有一本没导完的书时，启动后通知中心有一条「《阿Q正传》没导完」带「接着导入」，旧库搬走时点它弹面板、取消后提醒还在，搬回来再点就接着导完、提醒消失、回执里不再有没导完的书；两个工作区窗口时，在第二个（活跃的）里点入口，面板和之后的对话框都在第二个，中途切到第一个也不跟过去，之后在第一个里点入口就归第一个 |
| `tests/catalog.rs`（2，2026-11-21） | 丢失检查：合成 0.1 库导入后每张表的 0.1 行都对上（带过来的加回执记了不带的），三十多类各自数到了（同日起多一行 `entity_snapshot_history (checkpoint)`）；反面对照：导入后从书目文档里删掉一条批注，检查只报这一条（表 `comment`、书、id）；把回执里一条「不带」的记录删掉，那条关系就成了没交代的。删掉的章和要素（照 0.1 的删法）上的批注导进来，挂在回收站里的条目上；章的两条故事线归属存着、读出来不算，主故事线还在 |
| `receipt.rs` 单元测试（5）、`tests/differences.rs`（2）、`tests/defaults.rs`（改），2026-11-21 | 导完时说哪些和旧版不完全一样：源码里默认处理记下的每个代码都在 `defaults::CODES` 里、每个都有自己的一句，书目记下的每个丢关系的代码（`book.rs` 的 `relation-…-dropped`）都有句子、不留例外；作者定的三处：两种关系的中英文句子、小标题中英文、两句的对话框版本中英文，每种语言都是原句去掉最后一截，别的句子对话框照 `summary.md` 说，`summary.md` 里是全句、两种关系各一行、小标题带冒号；`import.v1.differences` 下的每一句都有代码用到、九种语言都有、不和简体中文相同，英文里除了「要素」「未分类」「幕」三个层级名没有汉字；简体中文几句钉住原来的字；`differences` 照 `summary.md` 的顺序、说法相同的合并、素材一行一个、不认识的代码说兜底的那句并计数、没导入的书什么都不说。一张覆盖每一句的回执和一次真实导入（合成库 `build_differences`：笔记里带表头和合并格的表格、一个找不到文件的图片、三种默认处理、一个空素材夹、一个网页素材、一张没有文件的图和指向它的链接、一条状态和勾选不一致的清单待办、两条去掉的关系，再加第二本书），把 `summary.md` 一行一行读回来（`common::parse_summary`），每本书的行、说法、个数和 `differences` 一样，展开后的总数也一样；默认处理的每一例都不落到兜底的句子，`summary.md` 里默认处理那块的个数等于回执的条数 |
| `tests/history_checkpoints.rs`（6，2026-11-21；第 6 条 2026-11-24） | 0.1 历史快照成了条目快照点：列出、预览、恢复都经 `entry_snapshot.*`，后台补点和退出时的点排在后面、不重复，续传不多写，丢失检查点名少了点的那一行（详见页首「0.1 的历史快照进条目的『历史快照』」的测试表） |
| `dr-view-import`：`tests/import.rs` 加 3 个，2026-11-21 | 在普通对话框里导 `build_differences`：`Done` 每本书的句子和个数与新库里的 `summary.md` 读回来的相同（说法相同的合并后），总数 24；中文「有 24 处和旧版不完全一样」、英文「24 places aren't quite the same as in 0.1」；收着时只有那一行、没有列表，点一下展开、两本书的行都画出来、句子是界面语言的（那两句是去掉「逐条列在下方」的，中英文都核对），两本书的素材行上面各有小标题、在前一行下面、第一行素材上面，列表不超过 232 像素高，再点收起；关掉对话框就忘了展开过。什么都没差时没有那一行，照缓存和账号库两行照旧（字也照旧），点了也打不开。两行都在时新的一行在它们下面、字对齐；这一行是带名字和展开状态的按钮（真窗口里读屏的树由场景查）；没有素材行时展开后没有小标题；列表用的是对话框的说法（`dialog_text`） |
| `dr-index/tests/m10.rs`（2026-11-08 起在 `dr-import-v1/tests/index.rs`） | 关掉导入时建索引（`index = false`），打开库时由 dr-store 补建；这个测试原来就在，只加了这一行 |

证据按 [F8 的做法](../foundations/f8-testkit.md#证据)：

- **契约类不提交 JSON。** 合成库上的在上面的测试里断言；五份测试库上的在 `m10-measure` 里当场断言，一条不成立就不写证据。
- **测量类**：`m10-m4-import.json`，格式 `dr-testkit/evidence/1`。输入是 `dr-import-v1`、`dr-index`、`dr-text`、`prose-metrics`、`dr-doc`、`dr-model`、`dr-store` 七个 crate 目录；其中任何一个变了，`cargo xtask evidence --check` 只报「过期」。测试库本身由旧客户端的种子和 `m10-fixtures.test.ts` 生成，不在 `next/` 里，所以不作输入，记在 `corpus` 里：生成器、生成时间、每份库的 SHA-256 和大小。
- 旧格式的 `m10-import.json`（第一个里程碑）和检查它的 `tests/evidence.rs` 删掉了。
- 第三个里程碑时机器太忙（负载 50–90）没重测；第四个里程碑等负载降到 10 以下重测，写了 `m10-m4-import.json`，删了 `m10-m2-import.json`。五份库上的契约全部成立：判为最新、其实不同的正文 0 篇，存得一致、往返一致、锚点全是光标、历史点和元数据都对、索引不落后、字数一致、每类正文都搜得到。

旧客户端：`./node_modules/.bin/vitest run src/renderer/services/v2-handoff src/renderer/lib/persistence-lifecycle.test.ts`、`pnpm typecheck`。

## 里程碑状态

| # | 里程碑 1 的内容 | 状态 |
| --- | --- | --- |
| 1 | 打开旧库：暂存副本、原库只读、补齐迁移、按登记表找出本机库和账号库 | 完成 |
| 2 | 读交接清单：逐篇核对版本和哈希；没交接默认拦住、列出无法证明的几篇、「仍然导入」、下载方式（文案键占位） | 完成 |
| 3 | 写新库：书目文档、正文文档（块 ID、人物链接、行内标记、批注锚点换光标加 `quote` / `snapshots` / `region`、位置键、退役取值、生成待办的确定 id）、存进 dr-store（来源 `import`）、历史快照回放成版本和历史点、资源文件、写作日设备键、帮手对话只读存档 | 完成 |
| 4 | 导入回执和给作者的摘要 | 完成 |
| 5 | 测试数据：样书、合成库、交接过的、没交接的；生成步骤写成可重复的说明 | 完成 |
| 6 | 测量与核对：零差错、锚点全成光标、历史点对得上、耗时和内存 | 完成 |
| — | 旧版交接补上按书数据（字数目标、关系颜色、固定位置） | 完成 |

| # | 里程碑 2 的内容 | 状态 |
| --- | --- | --- |
| 1 | 换用 F2 的接口：`label_at` / `label_many`、`Device::adopt`、回执写进 `0001` 的表；存档和本机表留在 `receipt.sqlite` | 完成；没有直接写 dr-store 表的代码了 |
| 2 | 进度回调：第几本书、第几篇，整体估计 | 完成（取消没做） |
| 3 | 历史快照的元数据按时间回放进书目文档；导入的历史点默认不修剪 | 完成 |
| 4 | 导入后由 dr-index 建索引，确认搜索、大纲、字数；量总耗时 | 完成 |
| 5 | 证据换 F8 的新格式，契约类改成断言 | 完成 |

| # | 里程碑 3 的内容 | 状态 |
| --- | --- | --- |
| 1 | 书架入口接走 `ImportLegacyLibrary`，系统面板选旧库文件夹，认出是哪个库 | 完成；面板不能先定位到旧版数据目录（待协调 15） |
| 2 | 闸门对话框：按书列出无法证明的正文，「取消」什么都不写，「仍然导入」照缓存导入 | 完成；说明句是占位（待协调 13） |
| 3 | 导入进度 | 完成；取消没做 |
| 4 | 结果摘要；原库只读、不动 | 完成 |
| 5 | 导完书架刷新，新书出现在书架上 | 完成（经 F3 的事件） |
| 6 | 截图（浅色、深色）、GPUI 测试 | 完成 |

| # | 里程碑 4 的内容 | 状态 |
| --- | --- | --- |
| 1 | 导入时认领旧版的安装身份，写作日接上旧版的设备键 | 完成；dr-store 加了接口，请 F2 审（待协调 16） |
| 2 | 能取消；导入途中退出 App 时先停下、库正常收尾 | 完成 |
| 3 | 先自动找本机的旧库、列出来让作者点，找不到再弹面板；不打 GPUI 补丁 | 完成 |
| 4 | 用调试桥在真窗口里点一遍 | 完成；修了一个英文折行 |
| 5 | 机器空闲时重测导入证据 | 完成：负载 7.0 时重测，`m10-m4-import.json` |

| # | 里程碑 5 的内容 | 状态 |
| --- | --- | --- |
| 1 | 启动时提醒「有一本没导完」，点了接着导；新文案进 `dr-i18n/own/` | 完成；外壳的通知加了按钮，请 F6 审（待协调 20） |
| 2 | 多窗口时 `with_workspace` 找派发动作的那个窗口 | 完成：先找活跃窗口；导入的对话框画在开始的那个窗口 |

| # | 里程碑 6 的内容 | 状态 |
| --- | --- | --- |
| 1 | 旧的 `element_template` / `chapter_template` 写进 F3 第七轮的模版文档，旧字段原样只读 | 完成；经 F3 新建要素时照它开头（测试过）；顺手修了 dr-index 把模版的字算进全书字数（待协调 21）；改了 `dr-import-v1`，`m10-m4-import.json` 会报「过期」，这一轮没重测 |

## 待协调

第一个里程碑的 12 条里，已经解决的：

- 1（导入的提交信息）由 F1 修好；
- 2（`label_at`）、4（`Device::adopt`）由 F2 补上；
- 3（回执表）一半：回执进了库，存档和本机表还在 `receipt.sqlite`，见下面第 3 条；
- 10（元数据回放）、11 的进度、12（索引）这一轮做了。

还开着的：

1. **F2：导入的文档会多一个 `close` 历史点。** 持有者关闭时只要这次打开有过提交就打 `close`，导入的那次 `import` 也算。于是每篇导入的正文多一个不保留的 `close` 点：
   - 它的书目文档版本是空的，因为正文先于书目文档存；
   - 它和 `import` 点在同一个版本上，是重复的。

   建议来源只有 `import`、`genesis`、`repair` 时不打 `close`，和 `records_periodic` 的口径一致。M10 这边不绕过它。
2. **F2（可选）：`NewLabel` 加一个可选的书目文档版本。** 现在 `label_at` 记的是书目文档当前落盘的版本，所以 M10 把书目文档分段存（每行历史一次追加、一次打点）。允许调用方给出书目文档版本的话，就可以一次存完再一次打完。现在的做法是对的，只是事务多一些。
3. **存档和本机表的去处**（原第 3 条剩下的）：
   - `archive_agent_*` 交给 M31（2026-11-21 已接：Agent 栏「历史」里一节「Drifting 0.1」，能看能搜、不能接着聊；读存档的是 `dr_import_v1::agent_archive`，只读，不迁移、不另存一份；导入同时多搬一张 `agent_chat_branch`，好照 0.1 只列现在那一支。见 [m31「0.1 的旧对话」](m31-agent-panel.md#01-的旧对话2026-11-21)）；
   - `local_agent_mcp_server` 交给 M32；
   - `local_agent_working_memory` 交给 M30（2026-11-21 已接：导入时写成每本书的工作记忆，见「0.1 的设置、快捷键和工作记忆」）；
   - `local_markdown_mirror_file` 交给 M40；
   - `local_setting` 交给 F6 的设置注册表（2026-11-21 已接：换库时每台设备一次带进设置，见同一节）。

   它们接手时追加自己的迁移，从 `receipt.sqlite` 读一次就行。
4. **F1：批注、补丁的正文和素材描述是纯文字**（F1 待协调 4）。有格式的计数并把原 JSON 存进回执；五份库里都没有。F1 加了富文本以后，可以从 `import_original` 补回来。
5. **F1：容器块 ID 没有地方放。** 引用块、列表项、任务项的块 ID 在 D3 里不是段落 ID。M10 把所有引用改指容器的第一段 / 最后一段，容器第一段没 ID 时拿容器的。P0-E 设想过「容器路径」，F1 没有采用；有了这条改指规则，目前不需要。
6. **F1：新版不认识的行内对象存不下**（`insert_text` 拒绝 U+FFFC，也没有 P0-E 设想的 `inline` 标记）。M10 从正文里去掉它，JSON 原样进回执；五份库和旧编辑配置里都没有这种节点。
7. **M24：删掉的内置样书不能回来。** 旧版的样书标记在 `receipt.sqlite` 的 `local_library_state` 里，M24 做首次体验时要读它。
8. **M36：一个账号只能由一台设备导入。**（2026-11-20 落地成「账号在新格式这边已有东西就拒绝导入」，见「登录状态下导入」；下面说的「之后的设备自己多出来的改动逐篇提示作者」没做。） 导入对等方是确定的：同一个旧库在两台设备各导一次，字节相同、合并后不重复（测试证明）。但如果两台设备上的旧库内容不同（第一台导入之后，第二台又在旧版里写过），两边会在**同一批操作 ID 下写出不同的内容**。Loro 合并时把后来的当作已有、悄悄跳过，两边从此不一致。所以 P0-E 的规则在 M36 里是必须的，不是可选的：第一台导入并把回执随 v2 上传；之后的设备只拉 v2，自己多出来的改动逐篇提示作者，作为普通编辑合进去。同一台设备上，M10 已经拒绝把同一本书导第二次。
9. **M09：恢复时的重名。** 导入的历史版本里，要素的名字或别名可能和现在别的要素重名。M09 的按对象恢复要照 0.1 的做法：重名时保留现在的名字和别名，只恢复别的字段。
10. **F6：界面。** 第三个里程碑做了，见「导入界面」。界面这边还要别的会话配合的，是下面第 13–17 条。
11. **F8：`f8-testkit.md` 的「待协调 → dr-import-v1」**：「证据换新格式」这一轮做完了，那一条可以删。
12. **F2：`Library::close` 返回以后，锁偶尔还占着一会儿。** 本 crate 的测试并行跑的时候，导入关好库、测试马上再打开，大约三次里有一次报「已在别的进程或句柄里打开」；单独跑从不出现。导入自己在建索引前也要关库再开，所以 `run::reopen` 遇到这个错会重试，最多 2 秒；测试里的打开也一样。还没查到根因：`close` 检查过没有别的克隆，锁文件随 `Inner` 一起放掉，按理不该晚。可能和并行测试里同时在跑的子进程有关（每次导入要跑一次 `lsof`）。请 F2 看一下，修好后两处重试都可以删。

13. **F6：新版自己的文案**（监管会话定了交给 F6 补）。旧版没有、界面上暂时显示键名的 14 句（`dr-view-import/src/copy.rs`；前 9 个键在 `dr-import-v1` 的 `gate::messages`）。该说的意思：

    | 键 | 意思 | 参数 |
    | --- | --- | --- |
    | `import.v1.blocked.title` | 有几篇正文可能少了最后几秒打的字 | |
    | `import.v1.blocked.no_handoff` | 这个库没有用旧版最后一版打开过 | |
    | `import.v1.blocked.unproven` | 有几篇无法证明是最新，列在下面 | 篇数 |
    | `import.v1.blocked.stale` | 有几章确定比作者写的旧 | 章数 |
    | `import.v1.blocked.changed_after_handoff` | 有几篇在交接核对后又被改过 | 篇数 |
    | `import.v1.blocked.sync` | 同步还有没解决的冲突 | |
    | `import.v1.blocked.get_last_release` | 怎么办：下载旧版最后一版，打开一次这个库再退出，然后重新导入 | |
    | `import.v1.action.download_last_release` | 按钮：去下载旧版最后一版 | |
    | `import.v1.action.import_anyway` | 按钮：仍然导入（简体中文已用作者定的「仍然导入」） | |
    | `import.v1.summary.already_imported` | 状态：这台设备以前导过，没有再导 | |
    | `import.v1.summary.already_in_library` | 状态：新库里已经有这本书（从别的设备同步来的，或在新版里建的），没有动 | |
    | `import.v1.summary.from_caches` | 有几篇照缓存导入，可能少了最后几秒的字 | 篇数 |
    | `import.v1.summary.account_libraries_left` | 文件夹里还有几个账号库没导（2026-11-20 起去掉了「等账号功能」那半句） | 个数 |
    | `import.v1.summary.carries_on` | 状态：这本书没导完（导入时退出了 App），再导一次这个库会接着导完 | |

    **已做**：新版自己的文案放在 `dr-i18n/own/`，`sync-locales.py` 把它并进 `locales/`；前 13 句是 F6 第五轮写的，第 14 句（`carries_on`）第十一批整合时补上，九种语言齐全，`copy.rs` 的占位删了。
14. ~~F6：两套浮层收成一套~~：**已做（F6 第五轮）**，外壳只留 `dr_shell::dialogs::{show, hide}`，`pages::add_layer` 删了；导入有东西要显示时 `dialogs::show`，回到空闲或只开着系统选文件夹面板时 `dialogs::hide`；对话框开着时工作区快捷键停。剩下的「多窗口时找派发动作的那个窗口」第五个里程碑做了（见上文）。
15. ~~F7：选文件夹面板不能先定位到旧版的数据目录~~：第四个里程碑改成先自动找本机的旧库、列出来让作者点，找不到才弹面板，没打补丁。
16. ~~F2 / F7：App 打开库时还没有 `Device`~~：F7 第二轮给 App 加上了；第四个里程碑导入时用 `Library::adopt_installation_id` 认领旧版身份（见「写作日和设备」）。**请 F2 审 dr-store 的改动**（见「导入界面 → 改到的别处」）。另外一点要 F2 知道：认领以后，这台设备以前打开过的**别的**库，下次打开时会看到「另一个安装」而换代（新的 Loro 对等方）；现在一台设备只有一个库，没有影响。
17. ~~F3：导入时退出 App~~：第四个里程碑加了退出钩子，先停下导入再退出（见「流程 → 进度」）。还剩一点：外壳先跑库自己的退出钩子（`Workspace::before_quit`），再跑导入的，顺序由登记先后决定；导入的文档由导入线程自己关，两者不冲突。系统直接结束进程（注销、程序坞里的「退出」）时不走钩子，下次再导会接着导完。
18. **M35：每个库自己的写作日设备键。** 旧版每个库根各有一个安装身份，新版一台设备只有一个（见「写作日和设备 → 边界情况」）。按账号分库时，可以考虑每个库记自己认领的设备键，而不是整台设备换身份。
19. ~~**F7（或作者）：退出时最多等 5 秒。**~~ F7 定为各等 1 秒、最多 2 秒（理由在 f7-platform.md：等的时候窗口冻在屏幕上，五秒没动静就像卡死；立刻停下不丢东西，下次接着导、逐字节相同）。第十三批整合时改了 `QUIT_WAIT_BOOK` / `QUIT_WAIT_NOW`。
20. ~~**F6：请审外壳的三处改动**~~（第五个里程碑，见「导入界面 → 改到的别处」）：通知的按钮（`NoticeAction`）、`with_workspace` 先找活跃窗口、`dialogs::show_in`。**F6 第八轮审过，三处都留下**；外壳又改了两处：对话框在自己窗口的点击里关（窗口正借出去）时以前会悄悄关不掉，现在 `show` / `show_in` / `hide` / `with_workspace` 经 `workspace::update_workspace` 等这次点击结束再做；通知的按钮点了不再连带触发整行的点击。
21. **dr-index / F2：请审 `TextDeriver::derive` 的一行改动**（第六个里程碑）。模版文档（F3 第七轮）原来按正文建索引，字数算进 `book_stats`、内容进搜索，和 `DocKind::is_book_text` 的约定不符；现在和书目文档一样记空索引。已经建过索引的模版文档要等它下次改动才清空（dr-store 没有「派生器版本」可以逼它重建）；模版今天才有，只影响开发库。改了 dr-index，它的测量证据会报「过期」。

22. **K3 / 作者：幕与幕绑定构想（作者已定 11-11：幕导入为幕轨道）。** 早期方案曾写「幕绑定的构想变成一条关系」，但没有指定关系类型与方向。

   **作者已定 11-11：幕导入为幕轨道（已落地默认行为，不建「大纲」关系，不再需要 `MappingChoices`）**：幕轨道是时间线视图里的泳道，里面的条目带区间长度（`span`）；每个时间线视图可以有零到多条幕轨道，新书默认没有。仅当旧库有幕时，导入在条目树顶层（`parent = None`）创建泳道层级「幕」（`TPL_ACT_TRACK`，`lane = true`，新建默认使用构想叶子模板 `TPL_IDEA`、允许模板不限、`home = None` 即住在本层下，条目 id 使用运行时实际生成的 UUIDv7），并加入默认时间线视图顶部且标为幕轨道（`act_track = true`）。每个旧幕按书序对应该泳道里的一个条目：绑了存活构想则复用该构想（住处不动，只加一条到「幕」的归属）；未绑或所绑构想已不存在／在回收站则在「幕」下新建同名条目并加归属（当叶子模板声明了 `color_field` 时按已有接口带入旧幕颜色）；一个构想绑了多个幕时按书序最早的一幕复用该构想，其余各自新建同名条目并记入导入报告（`act-binding-shared-idea-split`）。长度取该幕所有在默认视图有位置的章节从最早 `at` 到最晚 `at + span`（无 `span` 按默认块宽 `4.0`）；章节均无位置或空幕只加归属不给位置；第一个幕之前的章节不生成幕条目；多幕重叠照实写入；复用的构想若原本在默认视图已有位置则保留原位置不覆盖，并记入导入报告（`act-binding-kept-existing-placement`）。书稿下的幕分组照旧保留。

   **2026-12-04 作者定：幕变成标尺钉（推翻上面一整段关于幕轨道的做法）。** 一个幕只变成默认视图刻度尺上的一个标尺钉（`TimelinePin`，id 用旧幕的 id，带 `span`）：起点和长度取这一幕里在默认视图有位置的章，从最早的 `at` 到最晚的 `at + span`（没记长度的按默认块宽 `4.0`）；一章都没有位置的幕（含空幕）是刻度末尾的一个点，照「没有位置的卡」的落位规则一个一个往后排（`PLACEMENT_STEP`）。幕绑的构想还活着就绑在这个标尺钉上（`pin.entry`），不挪它自己的位置、不给它加归属；绑的不是活着的构想就不绑，钉子照样在。不再创建「幕」这个顶层层级（`TPL_ACT_TRACK` 这个模板还随写书模板来，只是不建条目）、不再把泳道标成幕轨道（`act_track` 整个去掉）、不再为未绑或绑丢了的幕新建同名条目。一个构想绑了几个幕时，几个标尺钉都绑这同一个条目（不再拆，`act-binding-shared-idea-split` 没有了）；构想本来就有位置也不受影响（钉子不动条目的位置，`act-binding-kept-existing-placement` 没有了）。第一个幕之前的章节照旧不生成任何幕的东西，书稿下的幕分组照旧保留，默认视图绑「故事线」这一层。
23. **K3 / 作者：新增「未归属」泳道在树里的住处和模板设置。** 旧版这条轨道是合成界面，没有树上的住处；方案规定要建泳道，但没有说放在哪层、默认叶子模板、允许哪些模板或新条目住在哪。清单最初用 `synthetic-lane-tree-home-and-template-settings` 保留泳道、成员和位置，名称有旧界面的明确来源，不另起名字。

   **作者已定 11-11（夜间队列第 6 项已落地默认行为）**：只在旧库存在「有叙事序（`narrative_order IS NOT NULL`）、但不属于任何故事线」的章节或构想时才创建「未归属」泳道；建在小说模板初始化实际返回的故事线入口（`roots.storylines`）之下、排在所有已导入故事线最后，使用和其他导入故事线相同的模板（`TPL_STORYLINE`）和层级设置（`home` 绑定初始化实际返回的书稿入口 `roots.manuscript`，绝不恢复 `root-manuscript` 类固定 id），名字沿用旧界面的「未归属」（`bottomTimeline.synthetic.unaffiliated`）；不设主归属（`primary = None`），位置照现有映射。该规则已是产品默认行为，不再需要 `MappingChoices`。
24. **K3 / K1：项目级故事线字段模板的去处。** 旧库 `project.storyline_template_kv_json` + `entity_kv_entry(owner_kind=project, namespace=storyline-template)` 是新故事线自己的字段模板，不是故事线的章节正文模板。映射表末行只说项目设定内容照搬，没有指定 v3 层级模板中落在哪个模块。清单用 `project-storyline-field-template-destination`，保留原始行和投影，不误塞进章的叶子模板。

   **K1 已回应（`dd39c0bd`）**：项目级故事线字段模板可落在 `TPL_STORYLINE` 的 `MOD_KV.config.initial_kv`，故事线自身键值行落在条目的 `kv:mod-kv`。具体接口见 [F1 的 K1 交回回应](../foundations/f1-model-doc.md)；K3 后半段已在 `d28e911d` 消费该接口并与清单逐项读回，第四十二批整合验收通过。
25. **K3 / K1 / 作者：关系类型的旧种类约束怎样转成模板约束。** `entity_relation_type_endpoint_kind` 的 `element`、`node` 等在 v3 都变成 `entry`；仅换成 entry 会放宽原来的限制，展开成导入时的模板集合又会影响以后新模板。清单最初用 `relation-type-template-restrictions` 保留原约束。

   **K1 已回应（`dd39c0bd`）**：现有 v3 关系类型同时支持端点 kinds 与模板约束。

   **作者已定 11-11（暂定默认行为，夜间队列第 6 项已落地）**：非内置关系类型的端点种类按 `node`、`element`、`category`、`storyline` → `entry`，`patch` → `patch`，`comment` → `comment`，`library_item` → `material` 映射并去重；`source_templates` 和 `target_templates` 留空，不展开成模板清单；旧的端点种类数组原样保存在导入回执 `import_original`（`collection = "relation_types"`，`field = "source_kinds" | "target_kinds"`）里以便日后还原；内置关系类型（`generic-association`）不动。这是作者重构关系类型前的暂定规则，已改为默认行为，不再需要 `MappingChoices`。
26. **K3：旧数据无法直接落进 v3 的情况，先报告再协调。** 无分类／分类已缺失的要素（旧列允许 NULL）、找不到住处的分组／归属、分组环、无书序的章节、没有起点或起点重叠的幕、构想残留书序、同名字段模板／同名字段多值、坏的章节模板、悬空关系／批注／时间钉／幕绑定。清单保留原始数据，用 `pending` 报告对应来源；缺分类不新造分类，环不自动拆，重叠边界不替作者选幕，多值不覆盖，坏模板不当成空模板。完整夹具是正常映射数据，异常回归在临时库中修改它；真正导入时的提示／阻止／修复策略留给后半段协调，不改变定稿方案。

   **2026-11-21 替作者定了，等作者过目**：这些情况现在都有默认处理、照导并记下，只剩读不出来或写不进去的仍然拒绝，逐条见上文「旧库里新版不能照原样收下的：默认处理」。

27. **K3 / K1：旧层级自己的颜色如何落位。** 幕、构想分组、分类、故事线各行可以有不同颜色；定稿结构列了模板的 `color`，条目 meta 只明确列出层级设置覆盖，没有明确列出颜色覆盖。清单 `Level.color` 保留旧值，尚不宣称它就是 v3 字段。请 K1 确认已有的覆盖接口或其他既定落点；导入不擅自加条目字段，也不为了保色自创一批层级模板。当前只钉住叶子模板数量，不钉层级模板的生成策略。

   **K1 已回应（`dd39c0bd`）**：分类、构想分组、通用分组、故事线的层级模板已有带 `color_field` 的 `mod-fields`，个别条目颜色写 `fields.mod-fields.color`。K3 后半段已在 `d28e911d` 用该接口保留旧颜色并与旧幕分组逐项核对，第四十二批整合验收通过；没有新造每色模板。

28. **K3 / K1：v3 正文链接的素材端点与模块选择。** `EntityKind::may_be_linked_v3` 放行 entry／material，但共用 `ProseTxn::link_entity` 仍按 v2 的 `may_be_linked` 检查，不能写 material；`EntityLink` 也没有 module 字段。不能重演第三十四批对 v2 行为的修改。当前 v3 预检对素材链接、显式模块以及需要指向特定正文的块链接返回 `v3-prose-link-writer-missing`，来源包含当前正文、历史和模板；不丢标记、不用 raw Loro 绕过 typed writer。样书转换也拒绝无法表达的链接。

   **已补齐（11-11 夜间队列第 2 项）**：`dr_samples::v3::map_entity_link` 与 `dr-import-v1` 的 `plan_v3`／`sync_v3`／`read_paras_v3`／`export_v3` 已将旧 `material`／`library_item`、显式 `module`／`targetModule` 以及容器跨度重映射后的 `targetBlockId`／`targetEndBlockId` 无损适配到 `ProseTxn::link_entity_v3`（覆盖当前正文、模板与历史快照），既有 v2 `plan`／`sync` 保持未改；损坏或未知种类的源链接继续 prewrite 结构化拒绝（`invalid-source-entity-link`／`unsupported-entity-link-target-kind`）。

29. **K3 / K1：分类字段模板的非空初值。** 旧模板 KV 行同时有 key 和 value；v3 `FieldDef` 能存字段定义但没有初值，KV 模块的 `initial_kv` 不能冒充字段默认值。当前完整夹具的初值为空，可以正常生成；旧库或历史里非空初值返回 `field-default-value-interface-missing`，不静默丢掉。字段模板重复名字、同一字段多值仍按 26 阻止。

   **已补齐（11-11 夜间队列第 2 项）**：`FieldDef` 新增可选 `default_value: Option<FieldValue>`，完成 Loro 读写往返、`entry_template.put` 类型／枚举项校验与 `entry.create` 默认字段初始化；`sync_catalog` 与 `v3::holds` 在当前分类模板与历史 `elementTemplateKvJson` 回放中无损保留并逐项核对非空初值，同时不覆盖已导入要素自身保存的字段值。

30. **K3：旧表格单元标记。** 现有旧正文规划把表格单元存成文本，遇到标记只记 `table-cell-marks`；直接复用会丢掉表格里的链接／格式。v3 预检返回 `legacy-table-cell-format-mapping`，等补无损映射后再放行；不修改既有 v2.2 行为。样书全文复制保留普通单元标记，但缺少 v3 单元链接转换接口的输入同样拒绝，现有两份样书不受影响。

   **已补齐（11-11 夜间队列第 2 项）**：`ProseTxn::set_table_cell_runs_v3` 与 `TableWriter::remove_cell` 提供带 profile 预检的富文本与 `EntityLinkV3` 单元格写入，`dr-import-v1` 的 `plan_v3`／`sync_v3`／`read_paras_v3`／`export_v3` 及 `dr_samples::v3::convert` 已支持带内联样式、多段合并、`hardBreak` 与实体链接的表格单元在当前正文、模板与多版本历史间无损导入与往返；超出当前 profile 的单元格标记或非文本块继续 prewrite 拒绝（`unsupported-table-cell-mark`／`unsupported-table-cell-content`）。
31. **K3 / K4：应用样书入口与 v3 索引接线。** 本段提供样书的 v3 生成／写库入口，原 App 仍按并存规则走 v2.2 的 `ensure_built_in`；旧索引不能用于 v3 书目。K4 接好新版工作区和索引后再切换默认入口／样书 once-only 接线并解除旧派生器门槛。本段没有跨入 dr-workspace、dr-index 或 dr-shell。
32. **交回检查 / M40：Markdown 往返的链接前感叹号（已修复、阻塞解除）。** 同步 main `16f062d7` 后，全量测试在 `dr-mirror::body::tests::what_is_written_reads_back` 生成并稳定复现了失败：普通文本反斜杠和 `!` 后紧接带链接的「钟」，写出后被读成图片，只剩反斜杠。生成器的 `out.ends_with("\\!")` 把偶数个反斜杠也当作感叹号已转义。自动保存的 proptest 种子为 `37793c5b665db11cb1d76bdbe23dca949c368d4f15ef153ebb753c9c1a75c6d4`；直接运行同一测试二进制立即重现（0 通过／1 失败）。相关 dr-mirror／dr-export 源码与当时 main 一致。本项超出 K3 的两个 crate，作者明确授权后由 `897551ac` 一行修复并保留自动回归种子；定向 29 项和最终 workspace 2033 项均通过。

33. ~~**服务端 / M36：导入前「先占住」账号。**~~ 已做（2026-12-25）：第一批上传带 `expectEmpty`，服务端只在账号空着时收，两台设备同时导只有一台成（见「登录状态下导入」第 2 条）。

## 内核 v5 · 0.1 内置「关联」下的笔记关系（RI，2026-11-18）

从 0.1 导入的笔记和章、要素之间的关系，可以在对应条目的右栏「关系」中点「当前」查看。没有同名关系时建一种普通的单向「关联」，描述留空，笔记放在左边。已有规范化后同名的关系时，沿用其定义和方向。配对按 0.1 创建时间逐一进入共用的 `plan_relation_pair`，同秒内也按毫秒排序，时间相同按原始关系 ID 排序。两条笔记各自指向同一章时并成一行。规则见 [kernel-v5 第 19 节](../kernel-v5.md#19-关系重做)。

`dr-import-v1/src/book.rs` 按内置 ID 或 `generic-association` 键认出旧类型，保留每条已导入配对原来的端点、类型 ID 和时间（`import_original` 的 `relations / source-association`）。旧类型本身及图片、PDF、其他素材、批注、待办、补丁端点的丢弃口径沿用 RD。内置关系指到不可用的条目或指向自身时，原记录留在 `relations / dropped`，其余条目照常导入。共用落行路径在 `dr-samples/src/v3/catalog.rs`。新导入的续传沿用缓存的书目与历史版本。RI 之前中断的书目使用旧映射键，旧缓存需要保留并另选目标开始这次导入。

`dr-import-v1/tests/v3_import.rs` 核对合成旧库的内容哈希和修改时间、普通关系定义、左边的三条笔记、右边的章与要素、两行三对、同名合并、残留关系的回执及续导和重复导入。`v3_import_rd.rs` 核对未带过来的关系按第一个不支持的端点计一次。

## 0.1 的整库备份（2026-12-17）

2026-12-17 作者定：照推荐，新版收 0.1 的整库备份 `.drifting`（至少备份；单本书文件见「没做的」）。

- **入口。** 设置「本地数据」里「从备份恢复」那一行的「选择备份…」。选中的文件是 0.1 的备份（清单 `formatVersion` 为 1）时，不再说「这是 Drifting 0.1 的备份，这一版不能直接恢复……」，而是照 0.1 的规矩核对（清单、包里没有清单外的文件、每个文件的大小和 SHA-256），一边仍显示「正在校验…」，一边解压到当前资料库文件夹里的 `legacy-backup/<备份文件名>/`，摆成一个 0.1 资料库根目录（`databases/drifting-library.db` 加 `assets/<书>/<素材>/<变体>.<扩展名>`）；上次解压在那里的先删掉。然后这个对话框关掉，交给「导入 · Drifting 0.1」，和在文件夹面板里选了一个 0.1 资料库文件夹完全一样：同样的对话框、同样的回执、导成一个新的资料库，当前资料库原样留着。备份文件只读不写。
- **导入接不了时**（已经开着一个导入、正在换库）：对话框说「这是 Drifting 0.1 的备份，要用「导入 · Drifting 0.1」导入，现在没能开始导入。当前资料库没有改动。」
- **核对不过**（损坏、多了文件、路径不是 0.1 写的样子）：和新版自己的备份一样说「这个文件不是有效的 Drifting 备份，或已经损坏。」解压了一半的删掉。
- **代码。** 核对和解压：`dr-store/src/backup.rs` 的 `extract_legacy`（只管包，不管 0.1 的文件夹样子）；摆成 0.1 资料库：`dr-import-v1/src/backup.rs` 的 `extract`；对话框：`dr-view-transfer/src/backup.rs` 的 `restore_path`、`extract_legacy`、`set_import_legacy`；交给导入：`dr-view-import` 的 `import_folder`；接线在 `app/drifting/src/main.rs`。
- **测试。** `dr-store/tests/backup.rs` 的 `a_01_backup_is_checked_and_extracted_for_the_01_import`；`dr-view-transfer/tests/backup.rs` 的 `a_01_backup_is_handed_to_the_01_import`（解出来的文件夹 `locate::resolve` 认、不替换资料库、文件不动、导入接不了时说原因、没有导入时照旧拒绝）；`dr-view-import/tests/import.rs` 的 `a_01_backup_extracted_as_a_library_is_imported_like_a_chosen_folder`（合成 0.1 库打成备份、解开、导完，书在新库里）。

## 没做的，和下一个里程碑建议

- **没做**：
  - 按计划不在这一轮的：同步（M36）、Markdown 文件夹（M40）、`.driftingbook`（M41，书架上的「导入书」）。
  - 系统的选文件夹面板是原生窗口，调试桥点不到，真窗口验收里没走它（GPUI 测试平台上模拟过）。
  - 旧的 `.driftingbook` v1：CBOR 里包着 0.1 的同步包（第 2 版）和 Yjs 状态，新版没有 Yjs，读不了。2026-12-17 作者定：照推荐，单本书文件继续拒绝；拒绝的话改成让作者在 0.1 里「导出备份…」整个资料库，再在新版用「选择备份…」导入（见下面「0.1 的整库备份」）。
  - 资源文件的 `display` / `thumbnail` 只给新版自己解不开的图片搬（2026-11-21，见「资源文件」）；PNG、JPEG 等和 PDF 的不搬，新版显示时自己做（不写回库里）。
  - Windows 上「旧版是否开着」的判断（独占打开）只在 CI 能验。
- **下一个里程碑建议**：
  1. ~~按账号库逐个导入的流程~~：2026-11-20 改成登录哪个账号就导进哪个账号的书库（见「登录状态下导入」），不一次导多个库；
  2. ~~导入 `.drifting` 整库备份~~：2026-12-17 做了，见「0.1 的整库备份」；
  3. F2 不再给导入的文档打 `close` 历史点之后，测试里去掉对它的豁免（待协调 1）；
  4. 阶段 7：用最后一个 0.1 标签重新生成五份测试库，作为 release 附件，测试里钉住 SHA-256，`m10-measure` 改读附件。

## 代码位置

`next/crates/dr-import-v1/`：

| 文件 | 内容 |
| --- | --- |
| `build.rs`、`src/schema.rs` | 嵌入并钉住 19 个已发布迁移；Drizzle 前缀规则；在副本上补齐 |
| `src/locate.rs` | 旧版登记表的规则：本机库、账号库、数据库和安装身份的位置；作者选的文件夹认成哪个库（`resolve`） |
| `src/staging.rs` | 暂存副本：是否被占用（别的程序只是看一眼就放开的不算，隔 0.3 秒再看，三次）、逐字节复制、前后比对、回放 WAL、检查、补齐 |
| `src/legacy.rs` | 读副本：书和各表的行、正文缓存和新鲜度、历史快照、同步阻断项 |
| `src/handoff.rs` | 交接清单：每篇的版本和哈希、原始设置、按书数据（含旧格式的退回） |
| `src/gate.rs` | 闸门、作者的选择、文案键 |
| `src/prose/` | `pm.rs` 解析（P0-E）、`plan.rs` 映射到 v2 段落、`write.rs` 写入、`read.rs` 读回、`export.rs` 导回旧 JSON |
| `src/anchors.rs` | `anchor_json` v1–v4、区域、UTF-16 偏移、按旧版规则找回 |
| `src/book.rs` | 结构化表 → 书目文档 |
| `src/run.rs` | 整个流程（`import_with` 写进新库文件夹，`import_into_library` 写进开着的库）、写进 dr-store、旧模版写成模版文档（`write_templates`）、资源文件、历史点、建索引 |
| `src/progress.rs` | 进度：步骤、计数、整体估计 |
| `src/meta.rs` | 历史快照的元数据：读法、对象的当前字段、回放、核对 |
| `src/receipt.rs` | 库里的回执表、旁边的帮手对话存档和本机状态、给作者的摘要 |
| `src/carry.rs` | 读回抄下的 0.1 设置、把工作记忆写成每本书的工作记忆、记下去向（`carried` 表和摘要末尾一节） |
| `src/tables.rs` | 100 张表的去向，和已发布迁移建出的表比对 |
| `src/verify/mod.rs` | 和 Yjs 真值核对、核对索引（测量和开发工具用，不属于导入） |
| `src/verify/catalog.rs` | 丢失检查 `check_catalog`：0.1 的每一行要么在新库里，要么回执记了为什么不带（2026-11-21） |
| `src/bin/m10-import.rs` | 开发工具：`discover`、`analyse`、`import`（`--progress` 打出进度）、`check`、`mapping-md` |
| `examples/m10-measure.rs` | 测量：五份测试库，断言契约，写测量证据 |
| `tests/` | 合成 0.1 库的整本导入 |

`next/crates/dr-view-import/`（界面）：

| 文件 | 内容 |
| --- | --- |
| `src/lib.rs` | `init`：接走书架的 `ImportLegacyLibrary`，把对话框加成外壳的一层 |
| `src/flow.rs` | 状态（本机旧库列表、选文件夹、导入中、被拦、导完、出错）、找本机旧库、导入线程、取消和退出时停下、摘要 |
| `src/view.rs` | 五种对话框 |
| `src/copy.rs` | 旧版没有的句子：占位键和作者定过的「仍然导入」 |
| `src/carry.rs` | 换库后每台设备一次带进 0.1 的设置和快捷键（表在 `dr-shell/src/settings/v1.rs`） |
| `tests/carry.rs` | 从对话框导入后的设置、快捷键、工作记忆和回执 |
| `tests/import.rs` | GPUI 测试平台上的整条路（用 dr-import-v1 的合成旧库） |
| `examples/import-capture.rs` | 截图（`--features capture`） |

## 附：100 张旧表的去向

由 `cargo run -p dr-import-v1 --bin m10-import -- mapping-md` 从 `tables.rs` 生成；测试保证它和已发布迁移建出来的表完全一致，多一张少一张都会失败。去向：`book-doc` 书目文档，`stats-doc` 统计文档（`stats:<书>`），`prose-doc` 正文文档，`prose-evidence` 只用来判断缓存新鲜度，`assets` 资源文件，`history` 历史快照，`local` 本机状态（在 `import-v1/receipt.sqlite`），`agent-archive` 帮手对话只读存档，`rebuild` 导入后重建，`drop` 不导入（旧机制，或留在旧库里的记录）。

| 旧表 | 去向 | 落到哪里 / 为什么 |
| --- | --- | --- |
| `agent_chat_binding` | drop | 帮手对话扩展的投递状态，留在旧库 |
| `agent_chat_branch` | agent-archive | 对话的分支（接着别的设备的对话聊时分出一支），只读搬过去，旧对话按它只列现在那一支 |
| `agent_chat_cursor` | drop | 帮手对话扩展的投递状态，留在旧库 |
| `agent_chat_delivery` | drop | 帮手对话扩展的投递状态，留在旧库 |
| `agent_chat_object` | drop | 帮手对话扩展的投递状态，留在旧库 |
| `agent_chat_queue` | drop | 帮手对话扩展的投递状态，留在旧库 |
| `agent_conversation` | agent-archive | 帮手对话的标题，只读搬过去 |
| `agent_mcp_server` | local | MCP 扩展配置；secret_* 只是钥匙串引用 |
| `agent_memory` | book-doc | 书目文档：Project Memory |
| `agent_permission_grant` | drop | 授权绑定旧工具版本，作者在新版重新授权 |
| `agent_runtime_checkpoint` | drop | 模型上下文检查点，可由消息重建，留在旧库 |
| `agent_runtime_element_patch_receipt` | drop | 结算记录（含 Yjs 状态向量），留在旧库 |
| `agent_runtime_entity_write_receipt` | drop | 结算记录，留在旧库 |
| `agent_runtime_event` | drop | 运行事件流，留在旧库 |
| `agent_runtime_message` | agent-archive | 对话消息，只读搬过去 |
| `agent_runtime_read_observation` | drop | 读取回执（含 Yjs 状态向量），留在旧库 |
| `agent_runtime_read_receipt` | drop | 读取回执，留在旧库 |
| `agent_runtime_result_artifact` | agent-archive | 工具结果，随对话只读搬过去 |
| `agent_runtime_result_blob` | agent-archive | 工具结果，随对话只读搬过去 |
| `agent_runtime_session` | agent-archive | 对话的运行会话，只读搬过去 |
| `agent_runtime_task` | drop | 长任务状态，留在旧库 |
| `agent_runtime_task_chapter_manifest` | drop | 长任务状态，留在旧库 |
| `agent_runtime_task_command` | drop | 长任务状态，留在旧库 |
| `agent_runtime_task_constraint` | drop | 长任务状态，留在旧库 |
| `agent_runtime_task_step` | drop | 长任务状态，留在旧库 |
| `agent_runtime_tool_call` | agent-archive | 工具调用，随对话只读搬过去 |
| `agent_runtime_turn` | agent-archive | 对话轮次，只读搬过去 |
| `agent_runtime_write_effect` | drop | 结算记录，留在旧库 |
| `agent_runtime_write_expectation` | drop | 结算记录，留在旧库 |
| `agent_runtime_write_review` | drop | 结算记录，留在旧库 |
| `agent_runtime_write_review_block` | drop | 结算记录，留在旧库 |
| `agent_working_memory` | local | 每本书的工作记忆文本 |
| `block_section` | drop | 已退役 Copilot 的滚动摘要 |
| `book_act` | book-doc | 书目文档：幕，书序上的分界 |
| `book_node` | book-doc | 书目文档：章节和构想；书序、叙事序是实数坐标，原样搬 |
| `comment` | book-doc | 书目文档：批注和待办；锚点变成一对光标 |
| `comment_action` | book-doc | 书目文档：只留「开 Agent 任务」，成为待办的 agent_conversation；Copilot 的采纳与拒绝不导 |
| `drift_group` | book-doc | 书目文档：构想分组树 |
| `element` | book-doc | 书目文档：要素；content_json 成为正文文档 |
| `element_category` | book-doc | 书目文档：分类；content_json 成为正文文档 |
| `element_patch` | book-doc | 书目文档：补丁；text_anchor_json 变成一对光标 |
| `entity_kv_entry` | book-doc | 书目文档：事实和字段模板，挂在所属对象下 |
| `entity_relation` | book-doc | 书目文档：关系 |
| `entity_relation_type` | book-doc | 书目文档：关系类型 |
| `entity_relation_type_endpoint_kind` | book-doc | 书目文档：端点种类，并入所属关系类型 |
| `entity_snapshot_history` | history | 历史快照：按渲染好的预览回放成可检出的版本和历史点，当时的标题等元数据回放进书目文档 |
| `inline_mention` | rebuild | 引用索引：导入后由 dr-index 按人物链接标记重建 |
| `library_item` | book-doc | 书目文档：素材；笔记正文成为正文文档 |
| `library_state` | local | 库级标记：内置样书标记、交接清单 |
| `markdown_mirror_file` | local | Markdown 文件夹绑定；file_sha256 分辨文件是否被外部改过 |
| `material_folder` | book-doc | 书目文档：素材夹树 |
| `node_content` | prose-doc | 正文文档：章节和构想正文；大纲、情节规划 JSON 是投影 |
| `node_storyline_link` | book-doc | 书目文档：故事线成员和主故事线 |
| `plot_grid_cell` | book-doc | 书目文档：情节规划格子 |
| `plot_grid_column` | book-doc | 书目文档：情节规划列 |
| `plot_grid_document` | book-doc | 书目文档：每章一张情节规划 |
| `plot_grid_row` | book-doc | 书目文档：情节规划行 |
| `project` | book-doc | 书目文档：书本身（书名、简介、最近删除） |
| `project_asset` | assets | 书目文档的资源记录；source.* 按 SHA-256 校验后经 dr-store 复制 |
| `storylines` | book-doc | 书目文档：故事线；content_json 成为正文文档 |
| `sync_app_authority` | drop | 同步 v1 引擎 |
| `sync_apply_receipt` | drop | 同步 v1 引擎 |
| `sync_blob_state` | drop | 同步 v1 引擎 |
| `sync_change_set` | drop | 同步 v1 引擎 |
| `sync_checkpoint` | drop | 同步 v1 引擎 |
| `sync_conflict` | drop | 同步 v1 引擎；有未解决冲突时导入前报告 |
| `sync_connect_attempt` | drop | 同步 v1 引擎 |
| `sync_connect_generation_attempt` | drop | 同步 v1 引擎 |
| `sync_cursor` | drop | 同步 v1 引擎 |
| `sync_entity_lifecycle` | drop | 同步 v1 引擎 |
| `sync_field_clock` | drop | 同步 v1 引擎 |
| `sync_frontier` | drop | 同步 v1 引擎 |
| `sync_frontier_gap` | drop | 同步 v1 引擎；有缺口时导入前报告 |
| `sync_generation` | drop | 同步 v1 引擎 |
| `sync_generation_purge` | drop | 同步 v1 引擎 |
| `sync_generation_writer_state` | drop | 同步 v1 引擎 |
| `sync_journal_truncation` | drop | 同步 v1 引擎 |
| `sync_local_object` | drop | 同步 v1 引擎 |
| `sync_mutation` | drop | 同步 v1 引擎 |
| `sync_order_register` | drop | 同步 v1 的排序键；派生的排序列给出同样的顺序 |
| `sync_provider_account` | drop | 同步 v1 引擎；账号归属由库文件本身决定 |
| `sync_provider_binding` | drop | 同步 v1 引擎 |
| `sync_quarantined_object` | drop | 同步 v1 引擎；有隔离对象时导入前报告 |
| `sync_reducer_base` | drop | 同步 v1 引擎 |
| `sync_reducer_snapshot` | drop | 同步 v1 引擎 |
| `sync_remote_object` | drop | 同步 v1 引擎 |
| `sync_restore_attempt` | drop | 同步 v1 引擎 |
| `sync_segment` | drop | 同步 v1 引擎 |
| `sync_set_tag` | drop | 同步 v1 的 OR-set 标签；aliases_json 已有成员 |
| `sync_transfer` | drop | 同步 v1 引擎 |
| `sync_yjs_materialization_receipt` | drop | 同步 v1 引擎 |
| `timeline_marker` | book-doc | 书目文档：时间钉 |
| `workspace_projection_change` | drop | 界面失效提示 |
| `workspace_projection_clock` | drop | 界面失效提示 |
| `writing_day` | stats-doc | 统计文档 stats:<书>：写作日，按（设备，日期） |
| `yjs_document_revision` | prose-evidence | 每篇的版本号：判断缓存是否最新 |
| `yjs_document_revision_provenance` | drop | 每个版本由谁写的本机审计 |
| `yjs_prose_command_receipt` | drop | Agent 幂等回执 |
| `yjs_snapshots` | prose-evidence | Yjs 状态：说明文档存在、被压缩过 |
| `yjs_updates` | prose-evidence | Yjs 更新：说明文档存在、改过几次 |

### RI 合并验收（2026-11-18）

合并树 `43ea6d9f1` 的全套检查通过，Rust 工作区 3120 项通过、0 失败、21 项原有忽略。搁下悬空、自指补修时对应回归失败，恢复补修即绿。macOS 副屏从已打开并保存的合成书发起导入，51 步通过，自动换到新库并在章的「关系 → 当前」看见两条同章笔记。空书架起步的自动换库保存错误在 RI 前的对照树也可复现，单独留待定位。

### 空书架起步的自动换库（2026-11-18）

上一节留下的错误不在导入，在作品主页：没打开项目时主页的全书、每日目标框是空的，底却是默认目标，释放闸门问主页时它说有一处没存，于是换库停在「未能保存」，导入显示失败；在空书架上直接退出也一样。主页现在一开始就让两框显示默认目标，见 [m02-home.md](m02-home.md)「没打开项目时」。macOS 副屏从空的「全部项目」发起导入 RI 的合成 0.1 库：修之前停在换库（`failed`、「Could not save」），修之后 26 步通过，自动换到新库，新库里没开项目时退出，再开导入的书，「关联」三对都在。

### 0.1 批注富文本无损导入（2026-12-13）

- `dr-import-v1/src/book.rs` 新增 `parse_comment_rich_text`，直接解析 0.1 `comment.body_json`（TipTap JSON）中的段落、引用块、无序/有序/任务列表、软换行、粗体/斜体/下划线/删除线/行内代码/高亮/链接与条目实体链接，经 `apply_rich_comments` 在 v3 书目回放时写入 `comments.<id>.body`（保留已有自动链接合并并保持纯文本批注和投射 TODO 字节不变）。
- 仅当旧批注包含批注富文本子集以外的节点或标记（如标题、代码块、表格、提示框、图片、分割线）时才写入 `"comment-body-formatting-kept-as-text"` 回执差异提示；同步升级 `v3.rs` 的 `mapping_key` 盐值（`rich-comment-bodies-v1`）。回归：`dr-import-v1/tests/v3_import_rd.rs::imported_comments_preserve_supported_rich_text_and_flag_only_unsupported`。
