# M41 导出

**2026-12-28，成稿少了什么要说。** 「已弃用」的条目照旧不进成书正文，但对话框里「只导成书正文」下面写「N 个已弃用，不导出」，树上那一行标题旁写「已弃用」；自己勾的时候它可以照常勾上。图片的文件不在这台电脑上时，其余照常导出，导完列出缺了哪几张（最多列八个，个数照实说）；已进最近删除的图片照旧不提。PDF 里没有字体画得出的字导完列出来（EPUB、DOCX 由读的程序选字体，不说）。文件名按各系统的上限截，不把一个组合字切成两半。实现 `dr-export` 的 `v3::ManuscriptOutline`、`files.rs`，界面 `dr-view-export/src/manuscript.rs`；测试 `dr-export/tests/v3.rs` 的 `a_discarded_chapter_stays_out_of_the_book_and_is_named`、`dr-view-export/tests/dialog.rs` 的 `a_discarded_chapter_is_counted_out_loud`。从右往左写的文字（阿拉伯文、希伯来文）2026-12-29 起在 PDF 里照它自己的方向排、字母连写：先断行，再按 Unicode 双向算法（UAX #9，`unicode-bidi`）给每一行排次序；一段以这种文字开头，两端对齐时最后一行靠右。测试 `manuscript/pdf/mod.rs` 的 `arabic_is_joined_and_drawn_from_right_to_left`、`pdf/layout.rs` 的 `a_line_with_arabic_or_hebrew_is_put_in_the_order_it_is_read`。

**2026-12-25，注销账号。** `book_file::copy_book(from, to, …)` 把一本书从一个书库直接搬到另一个，走的就是书文件导入那一套改写（`bring_in`），没有中间文件，也就没有书文件的大小上限；素材直接从那边的文件夹读。书目那篇文档最后写，所以 `settle_copy` 能在下次启动时说清停在半路的那一本是搬齐了还是要清掉重来。书还用自己的 id、而且它的 id 在那边都没人用过时，一个 id 都不改写，`dr-store` 的 `carry_book` 把只记在这台设备上的东西也抄过去（2026-12-25 起每个 id 都换新，2027-01-01 改）。用在账号书库变成本机书库的时候，见 [M35 注销账号](m35-account.md#注销账号2026-12-25)。测试：`dr-export/tests/copy_book.rs`。

**2026-11-17，RD。** 书文件仍为格式 5，读入时核对书目 `meta.relation_rows`。导入为新项目时，关系行的 `members` 键及描述、批注的条目链接随新 id 重写。成稿随条目模块输出，旧「关联」段已移除。项目模板只带关系定义。参见 [书文件测试](../../../next/crates/dr-export/tests/book_file_v3.rs)及 [项目模板格式](../project-template-format.md#6-自定义关系类型relation_types)。

> 2026-11-15 夜里（内核 v5 DW）：成书没有起点，导出的成书序列一律从根读（`book_sequence()` 接口不变）；不再拿到章节序号，章节标题的编号归任务书 T3b。书文件的重写器不再改写 `project.book.root`，旧书文件里带着的照样读进来、不管它。回归见 `dr-export/tests/v3.rs` 的 `export_reads_the_book_from_the_root_and_is_empty_when_the_book_is_off`。

> 2026-11-10 切换实施更新：默认新书与单本归档使用 canonical v3；旧分享 Markdown 入口退役，不自造 v3 分享格式。 当前范围、删除／保留边界和验收状态见 [canonical v3 切换](../v3-cutover.md)。下文历史交回记录保留其原语境。

## 内核 v5 T3b：导出成稿返工（唯一入口、整棵住处树范围、只导成书正文与单个条目标题开关，2026-11-16）

配合 [kernel-v5.md 第 3 节](../kernel-v5.md) 与任务书 T3b：

- **唯一入口搬到工作区的头像菜单（`dr-shell/src/account.rs`、`dr-shell/src/workspace/corner.rs`、`dr-view-export/src/lib.rs`）**：头像菜单是红绿灯右边那颗账户按钮落下来的菜单（`dr-shell/src/workspace/sidebar.rs` 的 `account_menu`）。
  - 去掉章节页右下角 `⋯` 与整本书页右下角 `⋯` 里的「导出成稿」，整本书页不再保留空 `⋯` 按钮；`Request::Manuscript` 收口为无参变体，不再支持从单章预设打开。
  - 工作区的头像菜单（`workspace-account`）在「导入　MD · DOCX · TXT」正下方、「提交反馈」正上方新增「导出成稿」（图标 `Icon::ArrowOut`）；`全部项目` 书架头像菜单（`shelf-account`）不显示该项。
  - 去掉 `Workspace::open_export` 对 `project.book.is_none()` 的早退拦截，无「成书」项目照常可打开「导出成稿」。
- **范围改为整棵住处树与「只导成书正文」开关（`dr-export/src/v3.rs`、`dr-view-export/src/manuscript.rs`、`dr-i18n`）**：
  - `dr_export::v3::Outline` 同时给出成书序列 `entries` 与完整住处树 `tree`（按 `BookStructureV3::children_of` 递归构建；归属／挂载不算子级，已进最近删除的条目除外）。
  - **开了「成书」的项目（`has_book == true`）**：树上方显示「只导成书正文」（九语言 `k4Book.only_book_prose`），打开对话框时默认开启，导出 `BookStructureV3::book_sequence()`（仅 `in_book = true` 的正文模块），下方住处树半透明禁用；关掉开关后可在住处树中手动勾选（点击层级条目级联全勾／全退整棵子树，单个条目可单独勾退，部分子项勾选时父层级显示短横线；左侧折叠箭头只收展显示、不改勾选）。
  - **没开「成书」的项目（`has_book == false`）**：不显示「只导成书正文」开关行，打开对话框时整棵住处树默认全勾，可直接导出或按需退勾。
- **手动勾住处树时导出全部内容并保留层级（`dr-export/src/v3.rs`、`manuscript/{mod,epub,docx,pdf}.rs`）**：
  - **哪些模块算内容**：按条目当前生效模板的模块顺序导出全部带数据模块——`prose`（无论 `in_book` 真假，含段落、H1/H2/H3、列表、代码、提示框、引文、分隔线、表格、活图片嵌入与图注、活 PDF 文件名行；注册未写的正文文档跳过且不新建）、`fields`（非空值按字段定义顺序导出为二列表格；`EntityRef` 解析为活条目标题，`Image` 指向活图片时导出图片块并以字段名作图注、指向活 PDF 时导出文件名行）、`kv`（非空键值二列表格）、`media`（活图片块＋图注、活 PDF 文件名＋图注行）、`patches`（粗体标题、原文引文块与正文段落）、`plot_grid`（含非空单元格时导出带行列头的表格）、`relations`（活端点角色与对象名二列表格）。结构视图模块 `children`（下面的条目）与 `members`（挂在这里的条目）自身不存条目内容、已删除资源、已脱离当前模板的保留内容不进成稿。
  - **层级标题与目录**：`Section::Chapter` 新增可选 `depth: Option<u8>`。手勾住处树时按树深输出逐层递减的标题字号与嵌套目录／书签（EPUB 嵌套 `nav.xhtml` / `toc.ncx` 与 `depth-0..5` 标题样式；Word 映射 `Heading1..Heading6` 且仅顶层分页使子条目紧随父层级；PDF 按树深缩放标题字号、缩进目录并生成嵌套书签树）；「只导成书正文」模式保持 `depth = None` 原有扁平行为。
- **「内容」合并为单个「条目标题」开关（`dr-view-export/src/prefs.rs`、`dr-shell/src/export_memory.rs`）**：
  - 合并原双标题开关为单个「条目标题」（`entry_titles`，默认开，设置文件按项目持久化为 `entryTitles`）。应用不自动给条目编号；正文内 H1/H2/H3 始终照常导出。
- **2026-11-16 返修（审出来的问题和作者定的十六处里的三处）**：
  - **范围树也列挂着的条目**（作者十乙，照左栏树，铺满第 56 条）：展开收别处条目的条目，先列住着的，再列挂着的（`TreeNode::hung`，`BookStructureV3::members_of` 的先后）；挂着的那几行没有收起箭头，缩进处画一条点线（一粒 1.5 px、每 3 px 一粒，`ink(4)`，不靠颜色）。勾那一行只勾挂在这里的这一处（`Options::hung` 记 `(宿主, 条目)`）；勾宿主连它下面住着的、挂着的一起勾；勾着的挂着的条目在宿主住着的那些后面再印一次，层级比宿主深一层；住处和挂处都勾了照印两次。宿主收起时挂着的行也收起。没开成书的项目打开时挂着的行也全勾着。
  - **成书是空的**（九丙）：开着成书、「只导成书正文」开着而成书里没有正文时，开关下面一行「成书里还没有正文」（`k4Book.book_prose_empty`，九种语言）；开关照样开着，树照样灰，「导出」照样点不了。开关关掉以后（自己勾）不写这一行（原型只画了开着的样子，照最保守的做）。
  - **选项印成界面上的字**：单选、多选里内置的那几个值（`draft`、`finished`、`discarded`、`drifting`、`resting`）照字段编辑器的 `option_label` 印本地文字，经 `Labels::options` 带进来；作者自己的选项照原样印。
  - **只印模板定义了的字段**：从旧定义留下来的值是保留内容，不进成稿（原来用原始 key 当标签印出来）；没有模板的条目不印字段。
  - **几个值怎么连**：照审阅卡引一个字段的值的连法（`dr_view_review::v3` 的 `format_field_value`，「、」），别称和多选都是。
  - **字照定稿原型**：格式写「DOCX」（`Format::label`），按钮是「取消」（`common.cancel`）。
  - 树最高 360 px（原型 340–360）。
  - **无障碍**：每一行行尾的勾是这一行的复选框（`Role::CheckBox`，全勾 `Toggled::True`、部分勾 `Toggled::Mixed`、没勾 `False`）；收起箭头是按钮（`Role::Button`、`aria_expanded`，标签用现成的 `v3Levels.expand` / `v3Levels.collapse`「展开…」「折叠…」）。
  - 开着成书的项目里关掉「只导成书正文」时，树上一开始什么都没勾：定稿原型画的就是这样（切到自己勾时勾的集合是空的），照旧不动。
  - `manuscriptExport.chapterCount` 没人用了，从 `keys.txt` 删掉。
- **回归**：`dr-export/tests/v3.rs`（`tree_selection_exports_all_content_modules_with_tree_hierarchy_across_formats`，2026-11-16 加 `choices_read_as_shown_only_defined_fields_print_and_hung_rows_print_again`；交回时说的「等 5 项」其实只新增了这 1 个测试函数，另外几项是改的旧测试）、`dr-view-export/tests/dialog.rs`（2026-11-16 加：「只导成书正文」开着时树点不动、成书是空的那一行、挂着的行）、`dr-shell/tests/m41.rs`（2026-11-16 加：从工作区头像菜单那一行打开导出；「全部项目」页的头像菜单、章和整书视图的「⋯」里都没有「导出成稿」）。

## 内核 v5 T3：单一成书顺序、去掉多处成书选择与正文嵌文件导出（2026-11-15）

配合 [kernel-v5.md 第 3、4、6 节](../kernel-v5.md)：

- **单一成书顺序（`dr-export/src/v3.rs`、`manuscript/mod.rs`）**：一个项目只有一处成书，导出统一读取 `BookStructureV3::book_sequence()`（覆盖 `BookRoot::Entry`、`BookRoot::View`、`BookRoot::Lane` 三种成书起点；成书起点外的章节条目不进成稿）。去掉 `Options.manuscript` 与 `ManuscriptOutline.parts`。
- **导出对话框与入口（`dr-view-export/src/manuscript.rs`、`dr-shell/src/workspace/corner.rs`）**：去掉对话框里的「选哪一处成书」下拉选择；项目关掉「成书」（`project.book.is_none()`）时，右上角菜单收起「导出成稿」入口，`Workspace::open_export` 与导出对话框双层拦截，不会打开文件保存面板（单项目归档 `.driftingproject` 照常可导出）。
- **成书正文嵌入文件导出（`convert.rs`、`manuscript/{epub,docx,pdf,text}`）**：
  - 活的**图片**嵌入块（`AssetKind::Image`）：EPUB（打包图片资源并输出 `<figure><img/>` + `<figcaption>`）、Word（`word/media/` 关系与 `<wp:inline>` 图框 + 图注段落）、PDF（`krilla` 绘制缩放图与图注行）三种格式均导出图片与图注（`look.caption`），忽略应用内展示用的 `look.size` 与 `look.align`。
  - 活的 **PDF** 嵌入块（`AssetKind::Pdf`）：导出为一行文件名段落（`asset.name`）。
  - 已进最近删除的资源或位于已删除资源文件夹下的资源不导出。
- **回归**：`dr-export/tests/v3.rs`（三种成书起点顺序、起点外条目排除、关闭成书返回 `NoChapters`）、`dr-export/tests/export.rs`（图片 + 图注 + PDF 文件名在 EPUB/DOCX/PDF 三格式导出及已删资源过滤）、`dr-view-export/tests/dialog.rs` 与 `dr-shell/tests/m41.rs`。

## 内核 v5 P2：全格式成稿导出与 Markdown 分享（2026-11-14）

配合正文统一成一种格式档（[kernel-v5.md 第 6 节](../kernel-v5.md#6-正文只有一种格式档)），`dr-export`（含 v3 `read_manuscript`）把条目正文里的列表、任务、代码块、提示框、高亮、行内代码与表格全部纳入成稿模型并写出，所有格式都不丢字：

- **Loro → 成稿转换（`convert.rs`、`v3.rs`）**：圆点／编号／任务列表保留层级（0–8）与勾选状态（任务段若链了已解决的待办批注则按已勾导出）；相邻代码块段合并为单个 `Block::CodeBlock`，相邻提示框段合并为单个 `Block::Callout`；表格保留行列结构及每个单元格的行内格式（粗体、斜体、下划线、删除线、行内代码、高亮、安全外链）并拆段内换行为单元格内行；行内 `Run` 新增 `code` 与 `highlight`。
- **三种成稿格式**：
  - **EPUB（`manuscript/epub.rs`）**：嵌套 `<ul>` / `<ol>`（任务带 `☐ ` / `☑ `）、`<pre class="code-block"><code>`、`<aside class="callout">`（浅底洗色，不用左竖条）、行内 `<code>` 与 `<mark>`、带细框线的 `<table>`。
  - **Word（`manuscript/docx.rs`）**：按层级缩进的列表段落（圆点、同级连续编号、任务框前缀）、等宽浅底 `CodeBlock` 段落样式、浅底收进 `Callout` 段落样式（无左边框）、行内 `Courier New` 等宽加浅底与黄色 `<w:highlight>`、等宽列 `<w:tbl>` 表格。
  - **PDF（`manuscript/pdf/`）**：悬挂前缀列表、浅底等宽代码块、浅底提示框、行内等宽字体切换与暖黄底洗色、跨页不断行的网格表格；`FontSet` 新增系统等宽字体探测并以子集嵌入 `/FontFile2` + `/ToUnicode`。
- **Markdown 分享与目录镜像**：`dr-export/src/markdown.rs` 与 `dr-mirror/src/body.rs` 同步输出列表、任务清单、围栏代码块、提示框、行内反引号、`==高亮==` 与管道表格，不丢文字。
- **回归**：`dr-export/tests/export.rs` 的 `chapter_with_every_format_exports_to_epub_docx_and_pdf_without_dropping_text` 与 `markdown::tests::unified_prose_formats_render_to_markdown_without_dropping_text`。

## K4 G4 条目快照随书搬运修复交回（2026-11-10）

第 65 批新增的 `entry_checkpoints` 清单存放在书文档里。整合者提供的未运行
交叉探针适配为 `dr-export/tests/book_file_v3_snapshots.rs` 后，首次实跑
0/1 失败：格式 3 导入成功，新条目的历史列表却为 0（预期 1），源书和第三书
的完整清单、版本、原始值与正文仍未变。原红为忽略目录
`next/target/g4-checks/snapshot-archive-before.log`。本次沿完整操作历史重映射
检查点 id、书、条目、正文文档和 frontier；标题、原因及未知清单字段保持字面值。
先校验源清单与真实历史，再在重写后的文档上检出对应版本，重算内容指纹和
清单校验和。损坏或缺失的检查点历史在任何导入写入前拒绝，不跳过或修补成成功。

公共地方只追加 `dr-workspace::commands::v3::snapshots` 的
`checkpoint_manifest_checksum` 与 `checkpoint_history_fingerprint` 两个纯数据
帮手，复用现有私有算法；后者缺少书副本时返回错误。2026-11-12 起导入对原始文档的
校验改用同一处的 `checkpoint_history_matches`：指纹算法那天换过，它新旧两种都认，
所以带旧指纹快照点的书文件照样能导入（[m09](m09-history.md)）。未改现有命令、注册表或
恢复行为；未删 v2.2 测试，无新增产品文案。三条永久契约已通过：两正文检查点
导入／预览／有守卫恢复／重开且原书和第三书不动；genesis-only 正文版本、
连续两次搬运、字面标题和未知字段保留、close capture 复用新指纹；六类损坏
清单均在写入前拒绝。原受控回滚回归照常保留，定向 Clippy 通过。

`dr-view-home/scenarios/book-history-v3.json` 保留原 33 步主流程并扩为 61 步，
标准 debug／`seed:v3-lite` 副屏实跑 61/61、0 pending：两正文历史导入后
预览、有守卫恢复、真实正文输入／读回／撤销与原书隔离均通过；Word 含新章节，
格式 3 归档含 106 个文档。结果、物理副屏位置与文件核对分别保存在忽略目录
`snapshot-archive-window-final/{result,secondary-display,artifact-checks}.json`。
首轮 52 步在第 49 步错误地把 `page.text` 的模块目录当正文，实际数据恢复已
通过；保留 `snapshot-archive-window/` 原失败，修正为模块注册核对及真实输入
读回，不作为环境重试或原脚本复跑通过。
G1 已声明的无法保真恢复形态仍按原 API 拒绝；
不借归档放宽原值、身份或版本守卫，不做 heavy 或新产品设计。

实现为 `ffee61d5`，窗口契约与记录为 `5fc370a6`；已 `git merge main`，
基线仍为 `0f562934`（含第 65 批）。fmt、全工作区 Clippy、完整测试
（2237 通过／0 失败／22 既有忽略）、xtask 含审计、public 和九语同步全过。
编译并发 3，测试单线程并要求字体；审计 972 个锁定包、0 漏洞、12 条既有
提示，public 5558 项。日志为忽略目录 `next/target/g4-checks/snapshot-archive-*.log`；
九语检查首次调用错脚本路径，原调用错误单独保留，使用实际脚本后通过。
交回指针为 `handback/k4-g4`，本批包含此前正式交回的回滚修复 `39416a46`。

整合者另报告：冻结组合 `3e9f6fbb` 的原搜索 60/60、文本素材 28/28 均一次
通过，精确素材批注读回与副屏位置已核对，证据在公共 Git 目录
`integration-evidence/batch-66/search-material-preflight`；这是整合者前置复核，
不是 G4 执行或最终整合全套，不据此提前关闭退回。第 66 批仍由整合者接收
本次正式归档修复后完成整合验收；未合入 main、未推送。

## K4 G4 导入失败回滚返修（2026-11-10）

整合中的原损坏 genesis 测试曾在导入返回错误后遗留一个新 book 文档；
G2 原二进制整文件第十轮再次失败，两份原日志由整合者保留。导入代码原已
在 `import` 前登记待清理文档，但 `import?`／`compact_now?` 出错会跳过
同步 `close`；普通 Drop 只排队关闭，回滚可能遇到仍占槽的文档，而旧代码
忽略该清理错误。本次在这些错误路径也先关闭自己的句柄，再执行回滚；
清理遇错仍继续其他文档及资源，并返回同时包含导入与清理错误的 `Rollback`。
未改存储层、共享接口或产品文案；未删除 v2.2 测试。

永久回归沿用 testkit v3 Tiny：现有 append 故障注入使最后 book 写入失败，
通道卡住其关闭重试的提交事件，固定 holder 尚未释放的次序。修复前稳定
遗留新 book（`import-rollback-gated-before.log`，0/1）；修复后关闭重开
仍与原文档清单一致，原书摘要不变，回滚不抢先删除。另验外部读者持有导入
正文时明确返回清理错误，同时清掉其他新文档，不掩盖残留。原损坏 genesis
测试仍保留（错误为 Loro UsedOpID）。这验证了相同错误退出路径的竞态，
并非捕获 G2 原失败时的完整线程轨迹。定向 6/6 通过，日志在忽略的
`next/target/g4-checks/import-rollback-contracts.log`；新基线全套也包含这 6 项。

已用 `d0ffb4a1` 合入 main `0f562934`（含第 65 批 `282587bb`）。新基线
fmt、全工作区 Clippy、完整测试（2234 通过／0 失败／22 既有忽略）、xtask
含审计、public 和九语同步全过；并发 3，测试单线程并要求字体。审计为
972 个锁定包、0 漏洞、12 条既有提示；public 为 5555 项。日志为忽略目录
`next/target/g4-checks/import-rollback-main65-*.log`。收到新 main 时中止的
旧基线完整测试退出码为 130，不计通过；旧基线副屏冒烟 33/33 的原件保留。
新基线标准 debug／`seed:v3-lite` 的 `book-v3.json` 副屏冒烟同样 33/33、
0 pending；Word 含新章节，格式 3 文件导回独立新书，原书仍在，窗口正常退出。
结果、物理副屏位置与文件核对分别保存在
`import-rollback-main65-window/{result,secondary-display,artifact-checks}.json`。

外部调用者仍持有新文档时不能代替它关闭；该情况会明确失败，不能声称任意
外部占用下都已原子回滚。搜索原 60 步与文本素材宿主仍按 M06／M07 的
协调组合验收，此导入修复不关闭那些待验项。

## K4 G4 本次交回（2026-11-10）

本批交回审阅／素材的只读接口、主页模板动作、v3 成稿与格式 3 单本书搬运；
实现提交为 `e788ebb0`、`134519fe`、`1c787a24`、`8e594f37`，冒烟为
`a225a829`。共享外壳仅增加 `pages::set_v3_home`、内部 `make_v3_home`、
工作区 `v3_home` 的创建／换库／显示挂接（3 文件、28 行），对应主页 GPUI
测试与真窗口冒烟。未删除 v2.2 测试；新文案 own 与生成文件九语言齐全。

已合 main `e7caf226`；fmt、全工作区 Clippy、测试（2141 通过／0 失败／
22 忽略）、xtask 含审计、public、九语同步与 diff 检查通过。编译并发 3，
测试单线程并要求字体；审计 0 vulnerabilities、12 notices。副屏隔离
`seed:v3-lite` 主流程 33/33、0 pending，Word 含新章节，书文件格式为 3。
下节保留两次启动／标签修正的经过；按新规未跑逐项截图与 heavy。

这不是 G4 全组完成：搜索／统计／审阅宿主还按原协调接线，审阅和素材的
写入将消费 K2 已交回的 v3 接口；主页元数据、写作日和带模块最近访问仍待
续接。不合 main、不推送；本批的真窗口成功不代表上述未完流程已经验收。

## K4 G4 v3 成稿和单本书文件

`dr_export::v3::outline/read_manuscript` 从成书层级下面的活叶子读取原稿，
只计住处、不因归属重复，保持条目树的文稿顺序；一条目内按当前模板的正文
模块顺序拼接，不插入模块标题或说明。祖先已回收的叶子不导出；层级说明、
模板正文、素材、批注、保留但已不在模板中的正文不自动放进成稿。保留内容的
完整搬运属于单本书文件，不能以成稿导出代替。字段／键值／补丁／规划／关联
的其他导出格式仍按 F1 待协调，不在本转换自拟表示。

现有 `outline/read_manuscript` 入口按书版本分流，v2.2 保持原路径；v3
复用成稿 writer，H1/H2/H3 始终为原有三级标题，无内置幕或幕标题页。
选择范围使用条目 id、去重且保持书稿顺序；未写过的正文读为空但不创建文档。
现有导出对话框接同一入口，小说模板沿用其砂笔记号，未知记号回退通用方印。
新增「选中条目」「条目标题」「未命名条目」及条目数量写入 own 的九语言，
没有添加解释段落。契约用 v3 Tiny 种子，验证多正文、三级标题、回收恢复、
顺序、旧书路径和真实 GPUI 控件保存 Word。

单本书 v3 现在写格式 3（旧书仍写格式 2），对完整操作历史重映射全局实体、
文档和 genesis；书内模板／模块／字段标识保留。保留正文、模板正文、隐藏
时间线绑定和回收条目一起搬运；字段按写入时的类型识别引用，普通文字不
当作 id。变化中的导出拒绝发布，导入失败回滚已写入的正文。对话框消费同一
服务，新书始终独立于源书及另一次导入。

准备检查：主页、导出、搬运三 crate 定向测试 84 通过、0 失败、1 忽略，
包含原书删除隔离、genesis 锚点与历史字段识别，定向 Clippy 通过。
`dr-view-home/scenarios/book-v3.json` 在 seed:v3-lite 的副屏真窗口 33/33
通过、0 pending：主页新建章节、Word 成稿、书架导出与导入新书；另核对
Word 含新章节、书文件版本为 3。初轮副屏启动包装器因 PID 不同未被桥识别，
改用 exec 保留 PID 后原场景复跑；随后修正脚本的 More actions 标签，通过
轮及前两轮记录均留在忽略的 `next/target/g4-checks/`。完整检查结果见上；
切换前统一功能验收由整合者安排；目检、heavy 和 UI 打磨按 11-10 新规暂缓。

2026-11-08，第一个里程碑：成稿导出（EPUB / PDF / Word）和 Markdown 分享。计划见 [modules.md 的 M41](../modules.md)。排版搬自旧版 `src-tauri/src/manuscript_export/*`，放进新的服务层 crate `next/crates/dr-export/`；新写的是「Loro → 成稿」的转换和 Markdown；界面在 `next/crates/dr-view-export/`，外壳挂在页面右下角的 ⋯ 菜单。第二部分（同一天）是搬运：`.driftingbook` v2、导入 Markdown / 文本 / Word、整库备份与恢复，见文末「第二部分：搬运」。

## 做了什么（大白话）

1. **⋯ 菜单最上面多了「分享」和「导出成稿」两行**（旧版的位置和顺序）。章节页的 ⋯ 里，分享的是这一章；「通览全书」页现在也有 ⋯，里面只有这两行，分享的是全书。
2. **「导出成稿」对话框照旧版：**
   - 格式：EPUB、PDF、Word 三选一；
   - 范围：全书 / 选中章节。全书 = 除了「弃用」以外的所有章节；从某一章的 ⋯ 打开时，「选中章节」只勾着这一章。选中章节时下面列出全书章节（按卷分组，每章前面是它的圆印，勾上的行尾一个勾），上面一行「N 章」和「全选 / 全不选」；
   - 内容：卷标题、章节标题两个开关（书里没有卷时不显示卷标题）。**H1、H2、H3 永远全导出，没有开关**；
   - 书籍信息：书名（默认是书名）、作者、封面（选一张图片，旧版同样的处理：转正方向、长边最多 2560、重新压成 JPEG）；
   - 点「导出 EPUB」先弹系统的保存面板，选好位置以后在后台读正文、排版、写文件（先写临时文件，写完再改名，失败不会留下半个文件），状态栏显示「正在导出…」「已导出」或「导出未完成，请重试。」。
   - 格式、两个开关、改过的书名和作者名会记住，下次打开同一本书时还是上次的选择。
3. **「分享 Markdown」对话框照旧版：** 全书或这一章的完整正文转成 Markdown，只读显示；「复制全部」放进剪贴板，「保存 .md」弹保存面板写文件；下面一行字符数。全书很长时只排可见的那几行，不卡。
4. **排版和转换在 `dr-export`**（服务层，不带界面）：
   - **排版照搬旧版**：EPUB 3、Word、PDF 三个写出器、校验和各种上限都是旧版 `manuscript_export` 原样，只删了 Tauri 命令和对话框；旧版的格式验收测试也搬过来了，本机 macOS 上 PDF 的测试真跑了，没有中文字体的系统上照旧版跳过。
   - **「Loro → 成稿」是新写的**，规则照旧版 `manuscript-export.ts`：阅读顺序（第一卷之前的章节，再按卷）；正文的 H1/H2/H3 照三级标题导出，标题里没有字的去掉；段落保留居中、靠右和缩进 0–8；连续的引用段合成一段引文；分隔线照旧；粗体、斜体、下划线、删除线照旧；只有 http(s) 和 mailto 链接保留地址，别的链接只留字（旧版遇到这种链接会让整本书导不出来）；人物链接、批注、高亮只留字；章首章尾的空段去掉。
   - **Markdown 照旧版 `markdown-share.ts`**：全书时书名是 `#`，没有卷时每章 `##`，有卷时卷 `##`、章 `###`（第一卷之前的章也是 `###`）；章题下面是梗概（引文），再是正文，正文自己的 H1/H2/H3 往下挪到章题之下（最多 `######`）。全书分享连弃用的章也带上（旧版就是这样）。
   - **封面**：转正方向、长边最多 2560、压成质量 90 的 JPEG（旧版 `image_pipeline`）；新加的一点是透明的地方铺白底。HEIC、AVIF 读不了，会说读不了。

截图在 [m41/](m41/)：全书导出、选中章节（换成 Word）、分享这一章，浅色深色。

## 定下的事

- **入口**：章节和「通览全书」的 ⋯ 有「分享」「导出成稿」。F6 第六轮已在 `workspace::page_actions` 给构想、要素、故事线、类目页接上「分享」；它们不增加成稿导出入口。
- **对话框放在外壳给别的 crate 用的对话框位置**（`Workspace::dialog`，M39 的反馈也在这里），外壳没有为导出新加字段。
- **记住的选择存在设置文件里**：旧版存在 WebView 的 `localStorage`；新版由外壳（F6 第六轮）存进设置文件，跨重启有效。
- **保存面板从用户主目录开始**，建议的文件名是书名（旧版 `manuscriptFilename`：去掉文件名里不能用的字符，最多 35 个字）。
- **PDF 用的字体**：和旧版一样先试作者在设置里选的正文字体，再按 `dr-export` 的系统字体链。（这里原来写「新版还没有字体家族选择」，已过时：字体设置做好以后，`dr-shell/src/workspace/corner.rs` 打开导出对话框时把 `settings::fonts::resolved_prose_family` 交给 `ExportDialog::set_preferred_font`；2026-12-17 核对改正。）
- **`sync-locales.py` 修了一处**：按 `前缀.*` 整棵搬文案时，英文有 `_one`/`_other` 而中文只有不带后缀的键（`manuscriptExport.chapterCount`），原来会漏掉中文那一个，构建报「zh-CN.json lacks …_other」。现在整棵搬时也带上它（和逐个列出的键同一条规则，build.rs 本来就把它当作这门语言的 `_other`）。
- **PDF 断行改用编辑器的那一套**（`prose-linebreak`，simplifications.md 第 19 条「断行只写一套」）：比旧版的 `unicode-linebreak` 更严，「——」「……」不会被拆开，开引号不落在行尾；行内排版、标点挤压、两端对齐还是旧版的代码。旧版 PDF 的 `unicode-linebreak` 依赖不要了。
- **表格和嵌入**：旧版 ProseMirror 里表格是节点，新版是嵌入物。表格保留字：每个非空单元格的每一行一段，先行后列；素材嵌入和认不出的嵌入去掉（它们没有自己的字）。
- **Markdown 分享只给章节、构想、要素、故事线、类目和全书**：素材笔记旧版就没有分享，它的清单、待办在 Markdown 里也没有对应的样子。
- **不加说明文字**：文案全是旧版搬来的（`manuscriptExport.*`、`markdownShare.*`）。旧版分享对话框里的「正在复制…」（复制是一瞬间的事）和预览框的读屏标签没有用到，没搬。

## 接口

```rust
// 外壳（dr-shell）：
ws.open_export(dr_view_export::Request::Manuscript { chapter: Some(id) }, window, cx); // 或 chapter: None
ws.open_export(dr_view_export::Request::Markdown(MarkdownTarget::Book), window, cx);   // 或 Doc("node:<id>")

// 对话框（dr-view-export），测试和别的入口也能直接用：
ExportDialog::new(lib, book, request, locale, platform, window, cx)  // 发 ExportEvent::Close
dialog.manuscript_mut().unwrap().export(cx)       // 弹保存面板，写文件
dialog.markdown_mut().unwrap().copy(cx) / save(cx)
```

## 外壳里的挂接点（逐条）

1. `dr-shell/Cargo.toml`：依赖 `dr-view-export`。
2. `dr-shell/src/workspace/corner.rs`：
   - `export_items`：章节 ⋯ 菜单最上面加「分享」「导出成稿」两行，下面一条分隔线再接原来的写作状态；
   - 「通览全书」页的角上也画 ⋯ 按钮，菜单（`book_menu`）里只有这两行；
   - `Workspace::open_export(request, window, cx)`：把对话框放进 `Workspace::dialog`，对话框关掉时清空并把焦点还给工作区。

没有新字段，没有新快捷键，没有改渲染顺序。

## 测量（只作参考）

`lite` 种子（20 章、约 15 万字），release，机器有负载：

| 步骤 | 耗时 | 文件 |
| --- | ---: | ---: |
| 从 Loro 读出成稿 | 209 ms | — |
| EPUB | 10 ms | 53 KiB |
| Word | 7 ms | 21 KiB |
| PDF（含扫描系统字体） | 720 ms | 506 KiB |
| 全书 Markdown | 191 ms | 484 KiB |

都在后台线程，对话框只显示「正在导出…」。

## 测试

- `dr-export/tests/export.rs` 和搬来的格式验收（33 个）：大纲的顺序和分卷、正文变成段落和标题、选中的章节保持书中顺序和两个标题开关、Markdown 全书和单篇、没写过的章导出为空、`lite` 种子三种格式都能导出且能解开。
- `dr-view-export/tests/dialog.rs`（GPUI 测试平台，真实的库）：全书导出 EPUB（保存面板、写出的 zip、记住的格式）、只选一章导出 Word、从某一章打开时只勾着它、取消保存面板什么都不写也不报错；Markdown 复制进剪贴板、保存的文件和显示的一字不差。
- `dr-shell/tests/m41.rs`：从外壳打开（从章节打开时只选着这一章）、对话框盖住工作区、关掉以后位置清空；全书分享读出了全部章节。

## 待协调

1. ~~**F6（外壳设置）**：导出记住的选择跨重启~~：**已做（F6 第六轮）**，外壳启动时从设置文件填 `Prefs`、`Prefs` 一变就写回：账号值 `export.author`，每本书的 `export`（`format`、`actTitles`、`chapterTitles`、`title`）。
2. ~~**F6（⋯ 菜单）**：构想、要素、故事线、类目页最上面加「分享」~~：**已做（F6 第六轮）**，在外壳的 `workspace::page_actions` 里，⋯ 菜单和章节面板的悬停卡共用。
3. ~~**编辑器字体设置（F4 / F6）**：旧版 PDF 先试作者选的编辑器字体（`preferredFont`）；新版有这个设置以后传给 `read_manuscript` 的 `preferred_font`。~~ 已接（见「PDF 用的字体」）。
4. **M41 第二部分**：已做，见下文；分享链接属于在线服务，不在这里。
5. **dr-i18n**：`sync-locales.py` 的那处修复（见「定下的事」），请 dr-i18n 的维护者过目。
6. **进度表**：`progress.md` 的 M41 一行等合进 main 时由监管会话写。

## 代码位置

```text
next/crates/dr-export/                             排版（旧版搬来）、Loro → 成稿、Markdown、封面、写文件
next/crates/dr-view-export/src/manuscript.rs       「导出成稿」对话框
next/crates/dr-view-export/src/markdown.rs         「分享 Markdown」对话框
next/crates/dr-view-export/src/prefs.rs            记住的选择（外壳存进设置文件）
next/crates/dr-shell/src/workspace/corner.rs       ⋯ 菜单的两行、通览全书的 ⋯、open_export
next/crates/dr-i18n/keys.txt                       manuscriptExport.*、markdownShare.*（从旧版搬）
next/crates/dr-i18n/script/sync-locales.py         整棵搬文案时带上没有复数形式的语言的那个键
next/crates/dr-shell/examples/m06-m07-capture.rs   截图（加了 m41）
next/crates/dr-export/src/book_file.rs             .driftingbook v2：写出、读入、改写 id
next/crates/dr-export/src/import/                  导入 Markdown / 文本 / Word（解析、写进书）
next/crates/dr-view-transfer/                      书卡导出、导入书、导入文件、备份与恢复的对话框
next/crates/dr-view-transfer/examples/transfer-capture.rs  第二部分的截图
```

---

## 第二部分：搬运

2026-11-08 下午。监管会话派的顺序：`.driftingbook` v2、导入 Markdown / 文本 / Word、整库备份与恢复的对话框。读写在 `dr-export`（`book_file.rs`、`import/`），界面在新的 `next/crates/dr-view-transfer/`（依赖 dr-shell，和 M10 的 dr-view-import 一样；不能放进 dr-view-export，dr-shell 依赖它）。导入文件的解析和写入是后台子代理在自己的 worktree 里做的，合进来以后由我接界面。

### 做了什么（大白话）

1. **一本书存成一个文件，再导回来（`.driftingbook` v2）。** 2026-11-14 起扩展名改成 `.driftingproject`，界面上叫「导出这个项目」「导入项目」；导入按内容读，还叫 `.driftingbook` 的文件照样认（`book_file::LEGACY_EXTENSION`），见 m01-shelf.md 第五轮。
   - 书架上书卡悬停时多一个「导出这本书（.driftingbook）」的箭头（旧版的位置：编辑和移进最近删除旁边），点了弹保存面板，写出 `<书名>.driftingbook`。
   - 书架左栏的「导入书（.driftingbook）」原来只是个占位，现在弹文件面板，选了文件出一个「正在导入」的小对话框带进度条，导完对话框消失，新书出现在书架上（书架在索引写进来时会自己重读）。
   - 有一篇存坏了、读不出时（2026-12-29），其余的照样导出，导完说「有 N 篇内容读不出来，没有带上：第二章。」（`BookFileSummary::unreadable`）；书目文档坏了才整本不出。这样的文件照样导得进来：那一篇的历史快照还列着，点开说读不出来（没有正文可以核对，也没有可以回去的）；作者把那一篇重新写过以后也一样。
   - **导入永远是加一本新书**，不会盖掉任何书，连它自己的原书也不会：同一个文件在同一个库里导两次，就有三本并排。复本和原书不共用任何 id。
   - 带过去的：书目文档（章节、构想、故事线、要素、类目、关系、批注、素材、情节规划、幕、时间钉、设定、项目记忆、写作日、最近删除里的东西）和这本书的每一篇正文，**连同它们的历史**；图片、PDF 的原件、显示版、缩略图。不带的：这台设备的本机状态（最近打开、布局）、历史标签、派生索引（导入后重建）。
   - Agent 对话也带过去。有对话时，导完的「已导出」对话框第一句写「包含这个项目的 Agent 对话。」（2026-12-29，`BookFileSummary::conversations`），对话框就停着等作者关；没有对话、也没别的要说时照旧自己消失。
   - 出错时说旧版的那几种原因：不是 Drifting 的书、更新版本导出的、太大、文件坏了、没导成；导一半失败，已经写进去的全部删掉，库和导入前一样。
   - **素材原样带过去**（2026-12-28）：PDF 没有宽高，图片可以比「放进素材库」的 64 MiB 上限大（库里已经有的就导得出、导得回，单个最多 512 MiB）；以前导出的、带 PDF 的文件也导得回来。磁盘上缺了的素材不再让整本导不出：其余照常写出，导完的对话框列出缺了哪几个。
   - **一边写一边导也导得成**（2026-12-28）：导出先取齐同一刻的书目和每篇正文，期间变了的那几篇重取；一直在变（30 秒没有停下）才放弃，对话框说「这个项目一直在被修改，没能导出。停一下再试。」。
   - **旧版（0.1）导出的 `.driftingbook`（v1）读不了**：里面是 0.1 的同步包（第 2 版）和 Yjs 状态（P0-E 的结论），新版没有 Yjs。2026-12-17 作者定：照推荐继续拒绝，拒绝的话改成「这个文件是 Drifting 0.1 导出的单本书，这一版读不了。请在 Drifting 0.1 里用「导出备份…」导出整个资料库，再在这里用「选择备份…」导入。」（九种语言），因为 0.1 的整库备份现在能直接导入（见下面第 3 条）。
2. **把 Markdown、文本、Word 文件导进这本书**（旧版的「导入文件」对话框）。
   - 入口：书里左下角账户菜单的「导入　MD · DOCX · TXT」（旧版账户菜单的那一行；书架上的账户菜单没有这一行）。
   - 一次只导一种：章节（归到选的故事线，排在最后一章后面）、要素（归到选的类目）、构想。
   - 「选择文件」或「选择文件夹」（文件夹里只取 `.md`、`.markdown`、`.txt`、`.docx`，按自然顺序：`2` 在 `10` 前面）。每个文件加进来就在后台读，读完显示「就绪」，标题（开头的一级标题，没有就用去掉序号的文件名）可以改。
   - 「开始导入（N）」按顺序写；每个文件各算各的，要素重名的那一个报错，其余照样导进去；最后一行「完成 · 成功 N · 失败 M」。
   - 标题、引用、分隔线、居中 / 靠右、粗体 / 斜体 / 下划线 / 删除线、网址链接、段内换行都带过来；H4–H6 变成 H3；列表、代码变成普通段落；Word 里的图片去掉并提示。
   - **字一个都不少，少了就说**（2026-12-28）：一行一条的列表每条是一段；数字开头而不是从 1 数下来的列表（「1986. 那年…」）数字留着；没有人引用的 `[注]: …` 是作者的话，留着。Markdown 开头的属性（`---`）、Word 的脚注、文本框、批注、公式去掉时写明去掉了几处；Word 的修订按「全部接受」读，移动过的一段只读移到的地方。
   - **一行一段的文本**：空行隔开段落、一段里有几行的，照旧是一段；整份文件没有一处空行（两行以上）、平均一段超过 20 行、或者多数行首缩进的，一行一段（中文旧稿大多这样）。
   - **旧编码**：UTF-8、带标记的 UTF-16 之外，GBK（GB 18030）、Big5、不带标记的 UTF-16 会认出来；都不像才照旧替换成 �，并说「认不出这个文件的文字编码，有些字会变成乱码」。
   - **没导成要说对原因**：太大、不是 Word 文档或坏了、读不到、重名、没能写进项目，各说各的；选的文件夹里有打不开的子文件夹时说有几个，其余照样列出来。写入时可以「停止」：正在写的那一个写完，后面的留在列表里。
   - 写一篇的时间随字数长：16 000 行约几秒（以前是平方级，四千行就要七秒）。
3. **整库备份与恢复**（旧版「本地数据」里的两行，照 0.1 的文案）。
   - 备份：保存面板（`Drifting-<日期>.drifting`），「正在备份…」，写完说「已保存「…」。共 N 个项目、M 个素材文件，大小。」，本机缺了的素材文件也说一句。库照常用，不用关。写之前先把刚写的字数记下来，这样备份（和 `.driftingproject`）里今天的写作统计是全的。备份里没有主题、字号、快捷键这些设置，那一行的说明写着。
   - 恢复：选文件，「正在核对…」（检查每个校验和、数据库完好，旧了就在旁边升级；库照常开着），然后问旧版那一句：用哪个文件替换、备份时间、内容、有哪些书（最多列五本，更多时后面有「……」；备份里没记名字的用这里同一本书的名字，再没有就写「未命名」，不出现 id），以及「当前资料库会先自动存成恢复前副本」。「替换并恢复」交给外壳去关库、换库、重开；「取消」把核对出来的副本删掉。
   - 0.1 的整库备份（格式 1）：2026-12-17 作者定：照推荐，不再拒绝，交给 0.1 导入。照 0.1 的规矩核对后解压到当前资料库文件夹里的 `legacy-backup/<备份文件名>/`，对话框关掉，「导入 · Drifting 0.1」接着做，和选了一个 0.1 资料库文件夹一样（导成新资料库，当前库不替换；规则、代码和测试见 m10-import.md「0.1 的整库备份」）。导入这时接不了（已经开着一个导入）才说「这是 Drifting 0.1 的备份，要用「导入 · Drifting 0.1」导入，现在没能开始导入。当前资料库没有改动。」
   - 在「导入项目」里选了整库备份（两种格式都认，`dr_store::backup::is_backup`），会说这是整个资料库的备份、该到哪里用它。
   - **入口**：设置「本地数据」的两行按钮派发 `dr_shell::actions::{BackupLibrary, RestoreLibrary}`（监管会话和 F6 定的名字；这条分支上先加了这两个动作，F6 第六轮的分支也加了同名的，合并时留一份），`dr_view_transfer::init` 接住。
   - **换库已接上**：第十三批整合在应用里用 `dr_view_transfer::backup::set_replace(cx, …)` 登记了 `dr_shell::library::replace`，由外壳关库、替换、重开。没有登记替换步骤的测试宿主仍会核对、询问，确认后说明没能替换，库不动。

截图在 [m41/](m41/)：`transfer-book-importing`、`transfer-book-refused`、`transfer-documents`、`transfer-backup`、`transfer-restore`，浅色深色各一套。

### 文件格式（`.driftingbook` 版本 2）

```text
manifest.json                      format "drifting.book"、formatVersion 2、appVersion、exportedAtMs、title、book、
                                   documents[{id, path, sha256, sizeBytes}]、assets[{asset, variant, mime, ext, width?, height?, path, sha256, sizeBytes}]
docs/<n>.loro                      每篇文档的 Loro 快照（带历史），书目文档在最后
assets/<asset>/<variant>.<ext>     资源的每个存着的版本，原样
```

- 和旧版 v1（CBOR）不同，换成 ZIP 加清单：和整库备份（`.drifting` v2）同一种做法，大文件不用整个读进内存，也能用普通工具打开看。格式名和「最大 1 GiB」照旧版。
- 每个文件读进来都核对大小和 SHA-256；多版本（更新的格式）、旧版（CBOR 里写着 `drifting.book`）、不是书，分别报。

### 定下的事

- **新 id 怎么换**（这是这一部分最难的地方）：不能整篇重建（那要把每种集合、每个标记的写法都再写一遍，模式一改就漏），而是**改写每篇文档的变更**：
  - 用 Loro 的 JSON 变更（不压缩对等方），在**类型化的结构上**改（`loro::json`），不能先转成 JSON 文本再转回来——JSON 里的二进制值会变成数字列表，可合并子容器的标记（`ensure_mergeable_map` 留下的校验和）和批注锚点都会坏。
  - 换的 id：书本身、书目文档里每个集合的键、每篇文档的实体、每个资源。不含冒号的 id 换成新的 uuidv7；派生出来的 id（`rt-generic:<书>`、生成的 TODO `todo:…:<文档>#<段>`、位置链接）跟着里面的 uuid 走。字符串里的 uuid 按 uuid 的样子扫出来再查表，不会误伤正文——**正文插入的文字一个字都不动**。
  - 可合并子容器的名字（`🤝:$<集合>><键>`）按段拆开、去掉转义、换、再转义回去，所以不是 uuid 的 id（比如样书里的设定）也跟得上；容器的标记按新的父容器和键**重新算校验和**。
  - 每篇文档的「出生」变更（dr-doc 用确定的对等方写的第一笔）挪到新文档 id 的出生对等方上，这样它和这一版给新 id 写的出生变更**一模一样**，Loro 去重；写进去以后核对操作数，多一笔就当文件坏了。
  - 变更的 id 不变，所以批注锚点、块 ID、历史都照常能用。
- **写入顺序**：资源 → 正文 → 书目文档最后（书目文档一写进去书就出现在书架上）；失败就把写进去的文档清掉（清掉后再忘掉「已清除」的记录）、资源删掉。
- **注册了但没写过的文档不带**（比如一个从没打开过的类目页）：新库里第一次打开时照常新建。
- **导入文件**：解析和写入的规则见 `dr-export/src/import/` 的文档注释（子代理定的，我看过）：故事线可以不选（旧版必须选；F3 允许不选）；先用 F3 的创建命令建出来（每个文件一条可撤销的日志、命名规则照旧），再一次提交写上格式；中日韩字之间的软换行直接相连不加空格（旧版会加一个）。
- **入口放在哪**：书架上的两个动作（`ExportBook` 新加，`ImportBook` 原有）、外壳的 `ImportDocuments`（新加）都由 `dr_view_transfer::init` 用 `cx.on_action` 接，和 M10 一样；对话框是外壳的模态对话框位置。
- **正文模板随书走**：要素模板、章节模板（`template:category:<类目>` / `template:storyline:<故事线>`）是书的东西，`.driftingbook` 带上它们，搬书不丢。文档 id 按结构换：前缀不动，最后一段（主人的 id）换成新的，所以模板跟着类目、故事线的新 id 走，不管那个 id 是不是 uuid。成稿导出、Markdown 分享只读章节、构想、要素这些页，从不碰模板；导进来的模板在索引里是空的（dr-index 的规则）。
- **导入文件的警告**旧版没有，新写成自己的文案，九种语言：`importDialog.warnings.*`（按个数变复数），没导成的原因是 `importDialog.reasons.*`。dr-export 的 `ImportWarning` 只给类型和张数，对话框用 `documents::warning` 换成界面语言。
- **不加说明文字**：文案都是旧版搬来的；新写的只有 0.1 文件那两句和上面两句警告。旧版导入对话框「构想」那一项的键名是 `importDialog.targets.inspiration`，键名里的 inspiration 过不了术语门禁（构想只叫构想），所以把它的标签和说明原样抄进新版自己的文案，键名改成 `importDialog.targets.idea`。旧版导入对话框顶上那段「支持 `.md` / `.docx` / `.txt`…」的说明、没有故事线 / 类目时的两句提示没搬（这一版允许不选）。

### 外壳和其他模块里的挂接点（逐条）

1. `dr-shell/src/actions.rs`：新动作 `ImportDocuments`、`BackupLibrary`、`RestoreLibrary`（后两个和 F6 第六轮同名，合并时留一份）。
2. `dr-shell/src/account.rs`：书里的账户菜单加一行「导入　MD · DOCX · TXT」，派发它（书架上的账户菜单不加）。
3. `dr-view-shelf/src/view.rs`：新动作 `ExportBook { book }`、书卡悬停多一个导出箭头；删掉 `ImportBook` 的占位处理（不删的话动作到不了 `dr_view_transfer`）。
4. `app/drifting/src/main.rs`：`dr_view_transfer::init(cx)`（在 `dr_view_import::init` 后面）。
5. `app/drifting/src/main.rs` 在 `dr_view_transfer::init` 后面用 `set_replace` 登记 F6 的换库 `dr_shell::library::replace(cx, job, done)`（第十三批整合时接上；对话框换库时只留着根目录和版本，不持有库）。

### 接口

```rust
// dr-export
book_file::export_book(&ws, book, dest, &|Progress{done, total}| …) -> Result<BookFileSummary, BookFileError>
book_file::import_book(&ws, path, &|Progress| …) -> Result<BookFileSummary /* 新书的 id */, BookFileError>
book_file::book_filename(title)          // `<书名>.driftingproject`（2026-11-14 前是 .driftingbook）
import::{parse_file, import_docs, files_in_folder, order_import_files, ImportTarget, ParsedDoc, …}

// dr-view-transfer
book::{export, import, export_path, import_path}
documents::{open, show, DocumentsDialog}
backup::{backup, backup_path, restore, restore_path, Replace, set_replace, replacer}
// Replace = Rc<dyn Fn(StagedBackup, ReportProgress, &mut App) -> Task<Result<(), String>>>
// ReportProgress = Box<dyn FnMut(&dr_store::backup::Progress) -> bool + Send>
// 外壳关库、Library::restore_staged_with（传入 ReportProgress）、重开
```

### 测量（只作参考）

release，机器负载 21–25，导出到同一个库再导回来（新 id）：

| 书 | 文档 | 文件 | 导出 | 导入 |
| --- | ---: | ---: | ---: | ---: |
| dr-testkit 轻量种子 | 81 | 0.4 MB | 30 ms | 350 ms |
| dr-testkit 重型种子（100 章、150 万字） | 680 | 5.7 MB | 261 ms | 4.0 s |

都在后台线程，导入时对话框有进度条（每写完一篇走一格）。导入的时间主要花在把每篇文档的变更转成类型化 JSON、改写、再导入一份新文档，以及每篇写完后的压缩；重型种子 4 秒可以接受，真要快可以把改写放到多个线程（文档之间互不相干）。

### 测试

- `dr-export/tests/book_file.rs`：
  - 一本有链接、锚定批注、关系、图片文件、最近删除、写作日、要素模板和章节模板的书导出再导进同一个库：读起来和原书一样，原书没动，两本不共用任何 id，链接、关系、批注、故事线都指向复本自己，两种模板是复本类目、故事线自己的文档、内容相同，图片文件在复本的 id 下、字节相同，字数重建；同一文件再导一次，三本并排。
  - 导进另一个库、再导出、再导回原库，都和原书一样。
  - dr-testkit 的 tiny 种子（每种东西都有一点）和《慢钟》导回来，dr-testkit 的摘要（按名字不按 id 读整本书）完全相同，同库和另一个库都是。
  - 坏了的文件、不是书、0.1 的文件、更新版本的文件：各报各的原因，库里文档数和资源一个不多。
- `dr-export/tests/import.rs` 和 `src/import/` 的单元测试（子代理写的）：三种格式的解析、标题规则、写进书里再读回来。
- `dr-view-transfer/tests/`：书卡的导出动作经保存面板写出文件、导入时对话框出现又消失、多出一本书；不是书的文件报「这不是 Drifting 导出的书。」；备份写出真文件、恢复核对后问、确认后把核对过的副本交给替换步骤，替换失败说原因，取消什么都不交；不是备份的文件报「不是有效的 Drifting 备份」；设置的两个动作经保存面板、文件面板走到底（没登记换库时确认后说没能替换，登记了就把副本交给它）；导入文件：账户菜单的动作打开对话框，文件夹里只取能读的、自然顺序，标题可改，章节进选的故事线，重名要素单独失败；两句警告按界面语言（中、英单复数、韩）。

### 待协调

1. ~~**F6**：旧版文案里的「打开恢复前副本」按钮~~：F6 第八轮做了，「恢复…」旁边的淡按钮，在访达里打开恢复前副本的文件夹（`dr_store::Library::pre_restore_dir`，没有就先建）。换库（`dr_shell::library::replace`）第十三批整合时已用 `set_replace` 接上。
2. ~~**F2**：备份、核对、恢复的真进度~~：旧模块收尾里程碑已接 F2 的三个 `_with` 接口，见下。
3. **M01（书架）**：书卡多了导出箭头、`ImportBook` 的占位删了；导入完书架靠索引事件重读，F2 的导入不发书目事件。


## 旧模块收尾：备份与恢复的真实进度

2026-11-08，分支 `codex/legacy-m41-progress`。这是 M41 的一个收尾里程碑，不代表整个模块结项。旧版 `LibraryBackupSettings.tsx` 只显示忙碌文案；此处依据交接任务明确要求，把已存在的 F2 进度回调接到对话框。

- 备份改用 `Library::export_backup_with`，核对改用 `backup::stage_with`；复制的数据达到多少就画多少，不按时间模拟。
- 恢复的 `Replace` 接口多接一个可跨线程的 `ReportProgress`；应用把它原样传进 `Library::restore_staged_with`。外壳的关库、换库、重开流程没有改。
- 进度是**当前阶段**的字节比例：打包、解包、保存恢复前副本、复制素材有总字节数；快照、数据库核验、原子替换没有可用总数，仍是不定进度。恢复前副本阶段用旧文案「正在备份…」，复制与替换用「正在恢复…」。没有新增取消行为或说明句。
- 每次操作有独立的进度通道。完成、失败、核对后的确认，都会先收完本次通道，迟到的核对进度不会盖掉恢复进度或最终结果。窗口消失不取消已经启动的备份或替换。

契约在 `dr-view-transfer/tests/backup.rs`：真实备份、核对必须在结果之前报告非零字节进度；替换回调跨保存副本、复制素材、原子替换阶段显示对应进度，某一阶段到 100% 不代表操作完成，失败结果不会被迟到报告覆盖。已有取消、无效备份和设置入口测试继续覆盖。真实窗口沿用 `dr-cli/scenarios/restore.json`，验证设置入口、确认、换库、恢复前副本、无效文件拒绝；瞬时进度的阶段转换由可控制的契约测试断言。

仍留给后续：真实账号服务、签名发布和作者观感手测不在本里程碑。（当时写的「编辑器字体家族设置尚无可传给 PDF 的选择」后来已接，见「PDF 用的字体」。）

本轮真实窗口验收（`f5ca535b` 基线，2026-11-08）：`restore.json` 64 步通过、0 跳过；恢复确认、恢复后书架、无效备份的截图在 `next/target/acceptance/legacy-m41-restore/`，结果与截图只留作本机产物，不提交。

交回前检查：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（1675 通过、22 忽略）、`cargo xtask check`、`pnpm public:check` 全部通过。审计 0 漏洞，既有 12 条依赖提示及过期测量提示保留；本轮没有重测性能。

## 书文件格式 4（2026-11-13，[kernel-v4.md](../kernel-v4.md) §8）

- `.driftingbook` 的 `formatVersion` 升到 4，只读 4。3 是这个客户端以前的开发版写的，报「以前开发版的格式，这一版不读」（`BookFileError::Older`，界面文案 `projectPicker.bookTransfer.older`）；更早的照旧报 0.1 的书。
- 书旁边的两篇文档 `stats:<书>`、`checkpoints:<书>` 登记在书名下，导出时自动各占一个 `docs/<n>.loro`，书目文档仍排最后。导入时按文档 id 的种类选创世（两篇小文档用它们自己的创世版本 1）和改写方式，不再靠 `meta.v`、`meta.doc` 嗅探：清单文档里每次写过的快照点 id 都换新 id、清单内容按新 id 改写并重算指纹（核对规则照旧）；统计文档只换 `meta.doc`。小文档的 id 里的书不是这本书就拒绝，什么都不写。

## 统一条目（内核 v4）成稿导出与文件导入（2026-11-13，[kernel-v4.md](../kernel-v4.md) §7–§9）

- **成稿导出（`dr-export::v3`、`dr-view-export`）**：按 `BookStructureV3::manuscript()` 收集所有成书部分。只导出开着「算进全书」（`in_book`）的正文模块；各层「说明」（`in_book = false`）与没有成书正文的中间层都不进入成稿；一个层级若自己也有成书正文，排在它的子条目之前；H1、H2、H3 照旧全导出，无开关。一本书只有一个成书部分时不增加额外控件；有多个成书部分时，「导出成稿」对话框顶部增加「成书」下拉框（`manuscriptExport.manuscript`），按树路径让作者选择要导出的成书部分（从某一成书部分里的条目打开时，默认选中该部分）。
- **导入文档（`dr-export::import`、`dr-view-transfer`）**：去掉写死的「章 / 要素 / 构想」目标枚举与内置模板 id（`tpl-*`）。`ImportTarget` 直接收目标层级的条目 id；写入时校验目标是开着「层级」开关（`level = true`）的活条目，按 `resolve_level_settings` 取它的默认模板（含祖先层级与模板继承），并在模板有 `home` 泳道（如故事线层级）时把导入的新条目建在泳道住处且挂上该层级归属，同时对整条层级祖先链、模板和住处做前置条件守卫。若目标默认模板没有正文模块或有多个正文模块，单篇报错拒绝而不猜测写入哪个模块。「导入文件」对话框顶部用下拉框按树路径列出全书所有开着「层级」开关的活条目（如 `书稿`、`要素 / 人物`、`故事线 / 支线`），中文标签由「类型」改为「目标」，不加选项说明文字。
- **书文件对话框回归（`dr-view-transfer`）**：书架导入对话框遇到 `formatVersion: 3` 的 `.driftingbook` 时报 `projectPicker.bookTransfer.older` 且不写入任何文档；格式 4 导出导入继续携带 `stats:<书>`、`checkpoints:<书>` 与全部正文和历史。另为模态对话框里的 `Select`（导出成稿的「成书」与导入文件的「目标」）补上 `Select::in_dialog()` 浮层优先级，使下拉列表浮在 `Dialog` 之上且点击列表项不误触遮罩。

## 内核 v4 收尾（2026-11-13）

- 导入一篇文档：文字落进目标层级默认模板里第一篇「计入字数和导出」的正文，没有就落进第一篇正文（`dr_export::import::import_module`）；目标列表只列新条目的模板有正文的层级；失败时只显示翻译过的「错误」，英文原因只进日志。测试 `dr-export/tests/import.rs` 的 `the_text_goes_into_the_first_book_prose_else_the_first_prose`、`dr-view-transfer/tests/documents.rs`。
- 导入文件对话框和书文件搬运对话框（含「无法导入」）按 Esc 能关（工作中的不关）。测试 `tests/book.rs` 的 `a_refused_file_closes_with_escape`。
- 场景 `book-transfer.json` 在按《慢钟》的导出箭头前先滚动书架。

## 内核 v5：项目文件格式 5 与新标识改写（T8，2026-11-15，[kernel-v5.md](../kernel-v5.md) §13、§18）

- **格式版本升到 5，只读 5。** `.driftingproject`（导入仍兼容 `.driftingbook` 后缀）的 `FORMAT_VERSION` 升为 `5`：格式 `2`、`3`、`4` 均返回 `BookFileError::Older`，九种语言的 `projectPicker.bookTransfer.older` 更新为「这是以前格式的书文件，这一版已经不再读取。」（去掉「开发版」字样，因为旧格式并不限于开发版）；格式 `1` 照旧报 0.1 导出的书；高于 `5` 报更新版本导出的文件，拒绝时不写任何文档或资源。
- **变更重写器补齐格式 5 集合与文件／子部件引用（`dr-export/src/book_file/v3.rs`）。**
  - `plain_identity` 纳入 `asset_folders` 根集合，使素材夹自身的键值容器获得新 id；
  - 重写 `assets.<id>.{folder,trashed_with}` 与 `asset_folders.<id>.{parent,trashed_with}`，保持套嵌素材夹与最近删除的级联归属；
  - 修正媒体模块项路径匹配为真实的四段路径 `["entries", <entry>, "media:<module>", <item>]`，重写其中的 `asset` 字段，修复导出再导入后媒体模块文件报缺失的问题；
  - 重写字段模块里 `image`／`entity_ref` 字段的值（含 `portrait_field`、纯字符串／列表与带 `{"t", "v"}` 标签的 `FieldValue`），以及条目模板 `defs` 中 `image`／`entity_ref` 字段的 `default_value`；在同一笔变更中先写字段值、后设模板时回退读取变更末尾或源书定义，已定义为普通文本的字段则保持字面值不被误改；
  - 重写批注 `part` 中的 `media.asset`、`patch.patch`、`plot_cell.{row,col}`，以及正文和表格单元格内指向文件的链接（`kind = "asset"`）。
- **往返摘要与回归测试。** `dr-testkit` 的 `digest_v3`（不改公开签名）补齐 `assetFolders`、已删文件与 `trashedWith`、角色立绘 `portrait` 以及 `entity_links_v3` 文件链接；`dr-export/tests/book_file_v3.rs` 新增 `v5_showcase_archive_roundtrips_asset_folders_media_fields_file_links_and_comments`，在带真实图片／PDF、媒体模块、立绘与自定义图片字段及默认值、正文与表格文件链接、各模块子部件批注、套嵌回收站素材夹的 `showcase` 种子上验证格式 5 导出与两次同库导入往返一致、媒体与图片字段不报缺失、批注不标找不到原处、恢复「废稿」素材夹能把里面的文件与子素材夹一并恢复。

## 项目模板文件 `.driftingtemplate`（PT2，2026-11-16，[project-templates.md](../project-templates.md) §6、§9、§11、§15；[project-template-format.md](../project-template-format.md)）

- **单文件确定性文本读写（`dr-export::template_file`、`dr-workspace`）。**
  - `.driftingtemplate`（`format = "drifting.project-template"`，`formatVersion = 1`，上限 2 MiB）是一份键顺序与两空格缩进固定的 UTF-8 JSON 文本；同一份模板在相同署名条件下重复导出逐字节一致，写盘经临时文件与原子重命名完成。
  - `project_template.import` 与 `dr_export::template_file::import_template` 先跑封闭结构与代号校验器，通过后总是在书库新增一篇 `project-template:<id>`（`origin = "file"`），**绝不新建项目**；超大、不是模板、版本高于 1、带未知键（含已移除的 `project.book.root`、`credit.homepage`、`credit.derivedFrom`）或代号悬空的文件各自被拒，失败时书库一字不写。
  - `project_template.export` 与 `dr_export::template_file::export_template` 不改书库里的模板文档，只按导出人的显式账号显示名覆盖写出 `credit.author`；两个工作区命令均不向 Agent 工具目录与 MCP 暴露。
  - 署名写进文件前去掉控制字符（账号名字的校验不挡它们，模板的署名要求单行），去完是空的就不写署名（2026-11-16 修：原来名字里有换行这类字符时整个导出失败）。
  - 路径不是 UTF-8 时 `import_template` 拒收（「这个模板没能导入，请稍后再试。」），不再绕过 `project_template.import` 直接写库。
- **署名规则（`dr-account`、`dr-view-account`、`dr-shell`、`dr-view-transfer`）。**
  - 导出时只把当前已登录账号显式设置过的显示名（`dr_shell::account::author_name`）写进 `credit.author`；未登录，或密码免密验证码登录等尚未设置个人名字的账号（此时账号菜单仍回退显示邮箱 `@` 前缀，而 `author_name` 为 `None`），导出文件都不写 `credit`。
  - 离线资料缓存（`hosted-profile.json`）的格式升到 `drifting.hosted.profile.v2`：以前缓存进去的、没设名字的账号被填成了邮箱 @ 前面那段，读缓存时分不出来，离线导出就会写进署名；旧格式的缓存一律作废（下次联网再写新的）。
  - 导出一份从别人处导入、原本带他人署名的模板时（无论是否通过编辑工作区改过），导出文件里的署名都只写当前导出人的显示名（未登录或未设名字则不写署名），不写原作者，也没有 `derivedFrom` 或 `homepage`。
- **独立命令行校验器（`dr-cli`）。**
  - 新增 `cargo drifting template check <file.driftingtemplate>... [--json]`（给社区仓库的 CI 用），无需任何书库即可独立校验一个或多个模板文件；底层与 App 导入共用 `dr_export::template_file::validate_template_file`，结论一致。
  - **退出码**（2026-11-16 修）：全合格 `0`；有一个不合格（不是模板、版本更新、太大、损坏）`1`；参数写错（`template` 后面的子命令不认识、没给文件）或有文件读不了（不存在、没有权限）`2`。几种同时有时取最大的。
  - **输出**：人读的输出按给的顺序每个文件一行，合格的也照样打印（`ok: <路径> (<名字>, formatVersion 1, n templates, m entries)`），不合格的是 `invalid: <路径>: <原因>`，读不了的是 `unreadable: <路径>: <原因>`，都在标准输出里。`--json` 一个文件和多个文件是同一种形状：`{"valid": <全合格>, "files": [{"path", "valid", …}]}`，合格的一项带 `name`、`formatVersion`、`templates`、`entries`、`author`，不合格的带 `reason`（`not_a_template`、`newer`、`too_large`、`damaged`、`io`）和 `error`。
- **界面入口与拖拽导入（`dr-view-transfer::template`、`dr-view-shelf`、`dr-shell`）。**
  - 导出动作（`dr_view_shelf::ExportTemplate` 与供脚本调度的 `transfer::ExportTemplateById`）**不经过任何中间对话框**，直接弹系统保存面板（默认 `<模板名>.driftingtemplate`），成功后不弹窗。
  - 导入动作（`dr_view_shelf::ImportTemplate`）以及把 `.driftingtemplate` 文件拖到「全部项目」页上，把模板收进「我的模板」（`project_template.list`），不会建出项目。选文件窗口的按钮字是 `allProjects.importTemplateFile`（「导入模板（.driftingtemplate）」，PT3 画左栏那一行也用它）。
  - **打开着项目时拖进窗口不导入**（作者 2026-11-16 十六乙）：外壳只在「全部项目」页接拖进来的文件（`dr_shell::pages::set_all_projects_file_drop`，原来的 `set_external_file_drop` 收窄改名；`Workspace::render_shelf` 挂接，工作区自己的那一处去掉了）。
  - **一次拖进几个**（十五乙）：一个一个导，坏的跳过、接着导；最后只弹一次「无法导入」。只有一个文件时框里只写原因（和点「导入模板」一样）；几个文件时框里先写没导进去的文件名（等宽字），下一行写原因，坏好几个时每个文件名下面跟它的原因，按拖进来的顺序列（原型没画几个坏的怎么列，照最保守的做）。不是 `.driftingtemplate` 的文件照旧不出声。
  - **导入、导出失败的说法**（十二甲、十三甲）：照导入项目的原句，把「项目」换成「模板」，九种语言的新键 `allProjects.templateTransfer.{notTemplate,newer,tooLarge,damaged,importFailed,exportFailed}`（「这不是 Drifting 导出的模板。」「这个模板由更新版本的 Drifting 导出，请先更新 Drifting。」「这个模板太大，无法导入。」「这个文件已损坏，无法导入。」「这个模板没能导入，请稍后再试。」「这个模板没能导出，请稍后再试。」；损坏那一句本来就没有「项目」，字和 `projectPicker.bookTransfer.invalid` 一样，也给了模板自己的键）。标题「无法导入」「无法导出」照旧，导出成功不出声，「正在导入」照弹。支持关闭与 Esc 收起。
- **回归测试。** `dr-export/tests/template_file.rs`、`dr-cli/tests/cli.rs`、`dr-view-transfer/tests/template.rs`、`dr-account` 的离线缓存测试。

## CM3：`.driftingmodule`（2026-11-24）

`src/module.rs` 照 `.driftingtemplate` 那一套：「全部项目」悬停卡的「导出（.driftingmodule）」（`dr_view_shelf::ExportModule`，调试用 `transfer::ExportModuleById`）直接弹存文件窗口，署名是账号显示名；「导入模块」和拖到「全部项目」上的 `.driftingmodule`（和模板文件同一个拖放口，两种一起收）一个个导进「我的模块」，总是新加一份，不问；失败照模板的说法把「模板」换成「模块」（`moduleBench.transfer.*`）。测试 `tests/module.rs`。
