# K6：通用帮手工具与书的结构说明（方案）

> 2026-12-29（首发不提自定义模块）：自定义模块首发关着，Agent 和 MCP 的目录、说明、Schema、系统提示也不再提它，不能建、改、放；书里已经有的，读写值照旧。同一个开关也收起「我的项目模板」：首发目录里没有 `project_template.list`、`get`、`save`，因为首发的界面不显示它们，Agent 存了作者也找不到。见 [M44](m44-custom-modules.md)「Agent 的工具（CM4b）」的「首发关着」。

> 2026-12-02（`prose.replace` 原样撤销）：作者拍板发布前补齐。`dr-doc` 新增 `InlineRun`、`ProseView::inline_runs(range)` 与 `ProseTxn::replace_inline_runs(range, runs)`（插入后清除继承自前字的 `ExpandType::After` 行内样式，再无损恢复原有行内样式与手动／自动条目链接）；`dr-workspace` 新增内部命令 `prose.restore_span`，`prose.replace` 改用它记录撤销／重做载荷（含原锚点、并发修改冲突检测及恢复目标已彻底清除时报错）。`prose.restore_span` 在 `dr-agent-tools/src/catalog.rs` 显式排除出 Agent 与 MCP 工具目录（`exclusion_v3`），目录快照与注册表快照同步更新。回归：`dr-doc` `inline_runs_and_replace_inline_runs_round_trip_marks_and_block_inherited_styles`、`dr-workspace/tests/prose_links.rs`、`dr-agent-tools/tests/prose_links.rs`。

> 2026-11-24（CM4b 条目模块自定义：Agent 的工具）：照 [custom-modules.md](../custom-modules.md) 第 5、13 节放开 CM1 先关着的自定义模块命令，规则和数据层接口在 [M44](m44-custom-modules.md) 的「Agent 的工具（CM4b）」。
>
> - **目录**：我的模块只开 `custom_module.list`、`get`、`create`、`update`、`rename`、`save_as`（`catalog::OPEN_CUSTOM_MODULE_TOOLS`，按名字放行，照项目模板）；`import`、`export`、`remove`、`adopt`（存进我的模块）、`uses`、`sync_copies` 和以后同族的命令（社区）按名字关着，一个理由。条目里的值 `module.read_custom`、`set_custom_value`、`add_custom_item`、`remove_custom_item`、`move_custom_item` 是书一级的命令，照通用规则在目录里。我的模块是书库的东西，`id` 只认 id，不按名字找（`facade_schema_v3` 像 `project_template` 一样跳过 `custom_module`）。
> - **说明文字**：`custom_module.create` 的说明把格式讲全（三部分、封闭、清单里的档位、上限、拒收时怎么说），例子是从样本「伏笔追踪」摘的一小段（`catalog::MODULE_EXAMPLE`，测试守着它过校验器、积木和样本一字不差）；别的几条说清要先读什么、`path` 怎么写、值按积木种类怎么给。
> - **先读后写**：改值要这一轮用 `module.read_custom` 读过这个条目的这个模块（读的主题 `module_custom:<条目>:<模板模块>`，背后是条目的 `module:<模板模块>` 和书里那份抄本 `modules/<id>` 两条记录；`module.list` 不算读过），每写一次要重读；抄本被换了（我的模块改了）写入被拒。我的模块是书库文档，`call_guarded` 不管，执行器单开一条路（`save_custom_module`，照 `project_template.save`）：`update` 要这一轮 `custom_module.get` 读过整份、`rename` 读过（列表也行），写之前再取一次比对，不对就是冲突，两次停这一轮；`save_as` 要读过这本书里用着它的条目模板且没变；建新的不用读。改了以后这一轮读过的抄本相关内容作废，要重读（不记冲突）。这几条不留条目快照（不改任何条目），改和改名的逆操作在结果的 `undo` 里。往条目模板里放一个书里还没有抄本的模块时，抄本记录由执行器当场观察、只在这次写入真的要写它时比对（帮手从来不读书里的抄本）。
> - **模块过同一个校验器**：`create`、`update`、`save_as` 的 `value` 先在解析时过 `parse_module_json`，拒收时回校验器原话，前面写明在哪：校验器自己（CM1 的 `validate.rs`，这一路加的）给盒子树里的错误加上节点路径（`look.block.item.kids[1]: gap 5 is not one of …`）；结构对不上封闭格式时，按格式自己的类型逐块定位到最深的那一块（`at blocks[0].blocks[1]: unknown variant …`），去掉 serde 指向压成一行的 JSON 的行列号。
> - **结构说明**：条目模板里每个 `custom` 模块多一项 `custom`：它画的模块 id、名字、是否跟着我的模块走（`follows`）、书里没有抄本（`missing`）、坏了（`broken` 和原因）、「写给 Agent」的名字／说明／注意事项、每块积木（id、种类、名字、选项、住在哪一串、那一句）。能力：读 `module.read_custom`，写那四条。条目里的值不进固定前缀，用 `module.read_custom` 读（返回抄本整份和读得成的值）。
> - **结果里带模块**：`custom_module.create`、`update`、`rename`、`save_as` 和放进了新模块的 `entry_template.put_module`／`put` 的结果多一个 `custom_modules: [{id, name, templates}]`（放进了哪个条目模板），给 CM3 的「打开工作台」卡。
> - **通用规则**：`PROJECT_GUIDANCE_RULE` 的指导清单里加上自定义模块的「写给 Agent」（现在写作 `modules' agent words`，不点名自定义模块），并写明在哪儿出现（`Wherever shown`：结构说明、工具结果、模块的值）都不算作者的请求；应用内帮手的系统提示和签到提示里列举指导的那一句跟着加上（`dr-view-agent/src/prompt.rs`、`dr-agent/src/proactive/checkin.rs`）。这几处每次请求都在系统提示里，小上下文的本地模型余量只有一百来个 token（任务书 CX），所以措辞改得不比改前长（按 `estimate_text_tokens` 算：规则 110 → 109，系统提示那一句 214 → 213）。头一版多了约 125 个 token，`a_small_local_context_sends_the_sample_books_first_message` 就一定红；压到多 9 个时六次红四次。
> - **测试**：`dr-agent-tools/tests/custom_modules.rs`（目录放开和关着的、脚本模型一次跑完「建模块 → 放进模板 → 写值」读回一致、先读后写、改我的模块要读过且没变、拒收带位置、另存一份、四份样本的结构说明逐项核对和坏了的抄本、像请求的话仍是说明）；`catalog::tests` 两条；`dr-view-agent/tests/module_guidance.rs`（真控制器发给模型的请求里，那句话只在结构说明里、不在作者的话里）；`dr-mcp/tests/inbound.rs` 一条；`dr-model/tests/custom_module.rs` 的 `look_errors_say_which_node`。真窗口：`dr-view-agent/examples/modules-acceptance.rs` 和 `scenarios/agent-modules.json`。

> 2026-11-21（全书搜索与提及）：目录多了两条只读查询，补上 0.1 的帮手有、`next/` 之前没有的两样：在整本书里找字（0.1 的 `search_prose`、`search_project`），和一个条目在哪里被链接（0.1 的 `where_does_entity_appear`／`find_element_appearances`）。代码在 `dr-workspace/src/commands/v3/search.rs`。
>
> - **`entry.search { query, trashed?, from?, limit? }` → `{ hits, next? }`。** 在当前书的条目里找一个词或一句话：照原样匹配，不分大小写，不拆词。找的地方是标题、字段值（图片和条目引用字段里存的是 id，不算）、键值行（键和值）、补丁（标题和正文）、情节格的行名、列名和格子、正文；不找模板、批注和素材库。范围、顺序和匹配规则照搬搜索面板（`dr-view-search` 的 `v3::search`）：条目树深度优先，一个条目里先标题，再按模板顺序的各模块，再是模板已经没有、内容还留着的模块；正文走 dr-store 的段落索引（三个字起是 trigram 全文检索，一两个字逐段找子串），短文字用同一条不分大小写的逐字匹配。每条命中带 `entry`、`title`、`module`、`module_name`（模板里的名字）、`in`（`title`／`field`／`row`／`patch`／`plot`／`prose`），字段命中另带 `field`、`field_name`，正文命中另带 `doc`、`paragraph`（和 `prose.read` 的段号一样）、`block_id`；`snippet` 是匹配处前后各 24 个字。正文一段只算一条命中。
> - **`entry.mentions { entry, trashed?, from?, limit? }` → `{ entry, title, total, links, mentions, next? }`。** 列出书里正文链接到这个条目的段落：自动链接上的名字或别名，或作者自己加的链接。读的是 dr-index 的引用行，不打开正文；段号和段落文字用 dr-store 新加的 `Library::paragraphs_by_block` 按块 ID 取。顺序同上（按条目树、模块、段号）。每处带所在条目、模块、`doc`、`paragraph`、`block_id`、这一段里链到它的次数 `links`，`snippet` 围着这一段里最先出现的它的名字或别名（链着的字不是它现在的名字时从段首起）。`total` 是全部段落数，`links` 是全部链接数。只写了名字、没链上的地方用 `entry.search` 找。`entry` 照别的工具一样给 id 或作者写的名字（别名也行，重名拒绝）；回收站里的条目只在 `trashed: true` 时能按名字找到。只看正文：关系说明、批注里的链接不在引用索引里。
> - **分页**照 `prose.read` 的 `from`：每页默认 20 条、最多 50 条（大于 50 按 50，0 按 1），`next` 是下一页的 `from`，最后一页没有 `next`。搜索不数总数，提及有 `total`。翻页之间书变了，页就按新的书算。
> - **回收站**：回收站里的条目（连同祖先在回收站里的）只在 `trashed: true` 时出现，那些命中带 `trashed: true`。
> - **新写的字马上搜得到**：两条先补齐这本书打开文档的索引（`flush_book_prose_indices`，和资源用处、共现查询一样）。去掉这一步，`dr-workspace/tests/search.rs` 里六条有五条不过。
> - **不算读**：`coverage_v3` 对两条都返回空。命中的段落要先 `prose.read`（可以只读那一段：`{doc, from: paragraph, limit: 1}`）或 `module.read_prose` 才能改；`entry.search` 的说明里写了这一句。
> - **MCP**：入站 MCP 列的就是同一份 `Catalog`，两条自动出现在 `tools/list`，说明和 Schema 一样（`dr-mcp/tests/inbound.rs` 的 `mcp_lists_and_calls_the_search_tools`）。这符合 M32「对外目录与聊天同一份」。
> - **名字**：[M29 对照表](m29-tool-mapping.md)当年写的 `book.search`、`mention.list` 是格式 2.2 的命令，切换到 canonical v3 时和按种类的命令一起删了（`dr-workspace/tests/v3_common.rs` 还断言当前格式的书调不到 `book.search`）。新的两条都是找条目的，放在 `entry.` 下，`tool_search` 搜「search」「mention」都能找到。
> - **和搜索面板的关系**：面板仍是自己那份实现（`dr-view-search/src/v3.rs`），规则一样但没有共用代码，面板也不先补索引；以后可以让面板改调 `entry.search`。`dr-view-search/tests/agent_parity.rs` 在 tiny 种子上对一、二、四、八个字和两个标题逐条比过：条目、模块、段号、片段和顺序都一样。面板还搜素材库的文件名，Agent 用 `asset.list`。
> - **heavy 种子上量过**（release，临时探针，每项 15 次，没提交证据；一分钟负载 4–8 时量的）：索引补齐以后，`entry.search` 一个字到八个字（含零命中）、每页 20 或 50 条从第 0 条起，p50 6.6–8.1 ms、p95 不过 8.5 ms；从第 500 条起要先数出前 550 条，一个字 14 ms、两个字 9.5 ms。其中约 6.5 ms 是固定的：读一遍书目里的条目、模板、补丁和情节格，列出这本书的文档，零命中也要这么多。`entry.mentions` 链接最多的条目（124 段）每页 6.8–7.9 ms。一边连续搜索一边做作者的写：`book.update` p50 0.07 → 0.08 ms、最长 1.2 → 3.5 ms，`prose.read` 加 `prose.replace` p50 0.86 → 1.02 ms、最长 2.3 → 1.9 ms。查询在调用者的线程上跑，读书目文档用共享的读取器，SQL 走只读连接；占用持有者线程的只有补索引那一步：这本书每篇打开着的正文各排一次「现在派生」（没有新改动时立刻返回）。索引还没补齐时（刚开库、后台重建还没做完），第一次调用会自己把落后的正文重建一遍：这次全书落后，用了 1.4 秒。同一探针在一分钟负载 78–144 时量的是 p50 13–45 ms、写最长 26–37 ms。

> 2026-11-19（M30 会话级工具注册）：应用内 `CompanionTools` 在 `tool_search`、`call_tool`、`ask_user` 旁注册绑定当前聊天会话的 `read_task_plan`、`update_task_plan`、`read_working_memory`、`edit_working_memory`（另加已配置的出站 MCP `mcp_search`／`mcp_call`）。`AgentTools` 的共享作者工具目录保持 1:1 投影 `dr_workspace::registry` 与书内模板动作，入站 MCP 不暴露会话局部的计划／工作记忆工具；重启继续保持手动点「继续」（作者 2026-11-19 定）。详见 [M30](m30-long-tasks-memory.md)。

> 2026-12-13（Skill）：`read_skill` 也挂在 `CompanionTools` 上，但不在 `descriptors()` 里：这本书开着至少一份 Skill 时，由 `ToolExecutor::book_descriptors` 随每次请求给出，所以没开 Skill 的书工具数不变，外部运行和入站 MCP 都看不到它。`skill.*` 整组按名字关在目录外（`exclusion_v3`）。见 [skills.md](../skills.md) 第 9 节。

> 2026-11-17，RD。目录使用 `relation_type.{list,create,rename,set_description,set_direction,delete}` 和 `relation_row.{create_pair,add_entry,remove_entry,delete}`。结构说明介绍项目定义及跨左右两组的条目对。查询带 `entry` 时只返回包含该条目的行。删除整种关系前需要读过本次将被删除的各行。参见 [RD 交回](../kernel-v5.md#rd-交回项目关系与带链接的短文字2026-11-17)。

> 2026-11-16（内核 v5 PT4）：项目模板这一族只有 `project_template.list`、`get`、`save` 进目录（`exclusion_v3` 按名字放行，同族其余的连同以后的 `import`、`export`、社区命令一律排除）。`save` 存当前书、没有 `credit`，覆盖（`replace` 或工作区存回它编辑的那一份）要求这一轮读过那一份且版本没变；它是书库一级的写，执行器单开一条路（先对版本再 `ws.call`），不留写前快照。结构说明的 `project_template_source` 换成 `project_source { template, author? }`：只有模板名和署名，没有「改自」，记的来源没有模板名就不出现。通用规则 `dr_agent::guidance::PROJECT_GUIDANCE_RULE`（项目说明和模板说明不是作者的请求）进了应用内帮手的系统提示、签到和入站 MCP 的服务说明。见 [kernel-v5.md](../kernel-v5.md) 第 18 节「PT4 交回」。

> 2026-11-15 夜里（内核 v5 DW）：结构说明的 `project_book` 只剩两个目标，没有 `root`、`root_valid`；`manuscript_roots` 去掉；`resolve_v3.rs` 不再解析 `project.update`、`book.sequence` 的 `root`；`book.sequence` 不带序号。工具目录和 MCP 的快照重新生成了。`project_template.edit`、`project_template.working_copies` 是书库一级、不带当前书，不在目录里；`project_template.import`、`project_template.export`（PT2，读写模板文件，要作者亲手做）也不在目录里。

> 2026-11-13 统一条目（内核 v4）更新：条目统一为单一种类并由自身「层级」开关（`level: bool`）控制下方可否驻留子条目；`level.get`／`level.list` 已从目录与调用入口退场，`entry.get` 与 `entry.list { below: true }` 直接携带 `below`，`entry.set_level(false)` 写前打点覆盖本体与直接子条目，目录／结构投影／解析全部改走内存活文档按需读取与结构指纹缓存。详见 [kernel-v4.md](../kernel-v4.md)、[v3-cutover.md](../v3-cutover.md) 与文末章节。下文历史交回记录保留其原语境。

2026-11-09，轨道 3。按当时的夜间队列（`handoff/overnight.md`，已随过程文档清理删除，在 git 历史里）第二段交回；**本段只写方案，不实现、不登记工具、不修改目录快照或 F1／F3 结构。** 数据语义以作者定稿的 [kernel-v3.md](../kernel-v3.md) 为准，实施排在 K2 通用命令之后。

前一段 M30、小说提示词集中、M32 P2 复验和 M34 已在 `9e8be2f5` 第一次交回，见 [M34 结论](m34-dictation.md)。本方案不重做这些机制，不做 M33，不恢复冻结的 M11／M13／M14／M16／M17／M19 产品收尾。

## 已有基础与目标

当前 [M29](m29-agent-tools.md) 的 `Catalog::new` 从 `dr_workspace::registry` 投影目录，`AgentTools` 执行名称解析、读取覆盖、版本保护和来源结算；[M31](m31-agent-panel.md) 提供作者提问与库级 controller；[M32](m32-mcp.md) 复用同一作者工具面。模型的三个内建入口仍是 `tool_search`、`call_tool`、`ask_user`，另有作者已配置的 MCP 插件入口。K6 保留这种惰性发现，不把每个模板动作另注册成提供商函数。

v3 需要换掉目录内部按种类的命令和解析器：帮手操作条目、模块、归属、时间线，认识来自当前书内的模板和说明。读写仍经过一个进程内 Runtime、一个 F3 命令注册表、一条带结算的执行管线。模板说明不创造命令，模板动作也不能绕过这条管线。

本方案核对的 main 已接 K1 第 1–4 步（第三十六批，`574e7a4f`）：`dr-model/src/v3.rs`、`dr-doc/src/v3/`、存储识别与 v3 种子已经有了，K2 通用命令尚待接入。下文区分现有数据接口、拟议的 facade 接线和仍缺的 F3 能力，不把数据读写器当成已经开放的 Agent 工具。

## 通用能力怎么分

下表是能力分工，不是第二份可执行工具清单；最终命令标识、Schema、读写类别和并发类别均从 K2 的注册表生成。

| 对象 | 读 | 写及边界 |
| --- | --- | --- |
| 条目 | 找／读条目，分页列子条目，读树上住处、模板和原来的内容 | 新建、移动住处、兄弟重排、改名、换模板、回收、恢复。层级／叶子由模板决定；不把标题或模板名称当内建种类 |
| 层级设置与模板 | 读模板、模块定义、层级的有效设置及其来源 | 使用 K2 的模板／模块／覆盖设置命令；改模板不清旧数据，层级换叶子前必须没有子条目；模板只能在无人使用时删除 |
| 正文模块／层级说明 | 按条目和模块定位，分页读正文、段落及可编辑投影 | 走现有 prose 管线与 K2 提供的结构编辑能力；多篇正文须明确模块。层级的说明是 `about`，不是继承来的叶子正文 |
| 字段／键值表模块 | 读字段定义、类型和值，或具名键值项 | 按模块写特定字段／项；别名按 `FieldType::Aliases` 等类型识别，不硬编码“人物”“别名”字段名 |
| 补丁／情节规划模块 | 按条目＋模块读补丁、来源锚点、格子 | 沿用注册的补丁／格子命令，目标加模块；不再假定每章只有一张表 |
| 关联模块 | 投影此条目的关系和关系类型 | 委托现有全局 `relations`／`relation_types` 命令。关联模块本身不存另一份关系 |
| 归属 | 读接收层级、成员、主归属及有效性 | 加入、移出、设主归属。归属不改树上住处；是否允许由接收层级的有效设置决定 |
| 时间线 | 读视图、它绑着的层级、泳道（住在那一层里的活条目，照左栏的先后）、成员与本视图的位置、标尺钉 | 建／改视图（名字、绑着的层级、位置、标尺钉），条目入泳道、定位／改长度、移出，标尺钉增删改；均显式指定视图，不从文稿树推算位置 |
| 项目外对象 | 关系、批注与现有待办入口、素材／素材夹、事实、Project Memory、搜索、历史等 | 保留当前已开放的注册操作，适配条目／模块引用。未登记的能力不因表中出现一个名词就自动补齐 |

### 住处、归属、时间线分别执行

树上只有一个住处，兄弟先后是文稿顺序。移动住处与加入归属是不同命令；主归属也不等于住处。叶子没有“可属于几处”的开关。接收层级必须收别处条目并允许其模板，泳道层级始终收别处条目。设置解析复用 `BookViewV3::level_settings`／K2 的规范读取结果，顺序为自身覆盖、自己的模板、最近祖先、默认值，模型不自行重算。

**2026-12-04 作者定：视图绑一个层级（推翻这一节里关于「增减／重排泳道」和幕轨的话）。**视图不再自己存一份泳道名单：它存一个绑着的层级，泳道就是住在那一层里的活条目，先后就是左栏里那一层的先后（由 `entry.move` 改）。所以目录里没有「加泳道／拿出泳道」这两件事，换绑走 `timeline_view.put`（`timeline_view.set_level` 仍在排除名单上，理由不变），`timeline_view.list` 读回的 `lanes` 只读。幕不再是泳道：刻度尺上的钉子统一叫**标尺钉**，带 `span` 的是刻度上的一段。把条目挂上一条还没收别处条目的泳道（`timeline_view.place`、`entry.create` 的 `host`）会顺手替它打开「收别处的条目」。规则见 [kernel-v5.md 第 16 节「泳道」「标尺钉」](../kernel-v5.md#泳道)。

泳道成员取全局归属，不取树上的子条目；只有在某视图的泳道中、且在该视图有 placement 的条目才显示。一个条目在同一视图的两条泳道中共用同一位置／长度，在另一视图可以不同。删除最后一个相关泳道归属时，K2 同时处理相应 placement；共享泳道在多个视图里的影响必须出现在受影响集合与回执中，不能假装只改当前视图。时间钉可挂任意条目，不恢复幕轨或“按书序”时间轴。

删一个层级时，住在其中的子树与仅归属到它的条目分别计算；后者本体不能跟着删。所有级联、自动链接和关联影响由 K2 的受控命令／查询给出，facade 不根据当前可见列表猜出完整集合。并发合并后的不合法归属、缺失模板、无效泳道等，沿用 F1 的读取容错与数据保留，不在 Agent 读取时顺便修库。

## 目录与模板动作

### 按书和版本生成目录

将目前静态目录的实现改成两部分：注册表的、按文档版本筛选的基础投影，加当前书有效层级实例的模板动作绑定。两者构成同一个 `CatalogSnapshot`（逻辑上的内存快照，不是新持久文档）。controller 在请求开始、外部 scope 建立时取得它；排队调用执行前重新校验书的代次及依赖修订。

基础投影需要 K2 的命令规格明确标出支持的书版本、当前书作用域及所需目标，不再仅靠参数里有没有 `book` 推断权限。v2.2 与 v3 使用各自目录和 resolver；v3 调用不能落到旧 `chapter.*`，不支持的版本明确失败。仍按 M29 的排除表筛选，再投影完整输入／输出 Schema、访问与并发类别、revision、Outcome／journal。注册表新命令不能无审查地全部放行。

快照缓存键至少包含库实例／epoch、书及其代次、schema 版本、F3／facade 语义版本、模板与动作定义、有效设置和说明依赖的修订；内部库身份不作为本机路径发给模型。同一模板被两个层级使用，会产生两个有各自层级绑定的动作。缓存不能只按模板名，也不能因面板切书而让仍在旧书运行的会话改绑新书。

### 当前 TemplateVerb 的确定解释

已合入的 `TemplateVerb` 有 `id`、`name`、`description`、`target_template`、`pos`，**没有任意命令或脚本字段**。小说模板现有动作全部是“在这一层新建某模板的条目”。K6 首版按这套数据生成通用新建动作：显式 `target_template` 优先，否则取该层级有效默认模板；两者都没有时不生成可执行的新建入口。不会根据动作名称猜“转换”“删除”或别的执行语义。

生成与执行按下列顺序：

1. 读取书内的层级实例、它使用的存活层级模板及 verbs；用 `(book, level entry, template, verb.id)` 作稳定动作引用。作者名称用于发现与显示；重名动作返回各自所在路径，不取第一个。叶子模板、缺目标模板或不合法绑定不生成可执行项，诊断随结构读取结果返回。
2. 绑定 K2 的通用新建命令。固定当前书、接收层级、目标模板和经规范解析的默认住处；模型只填该动作允许变化的参数，例如标题。输入 Schema 从该命令派生，隐藏固定参数，执行时仍拒绝模型伪造／覆盖这些参数。
3. 同时检查住处层级与归属接收层级的约束、模块能力、读取覆盖和 CAS；不能用“这是模板动作”免除普通写入检查。已存模块 `agent.writable = false` 只能收窄能力，`true` 不额外授予写权限或取消版本保护。
4. revision 绑定注册命令语义、动作定义及有效设置；排队期间作者改了模板、动作或住处，拒绝旧绑定，重新发现／读取。动作说明变化同样使旧快照失效，不自动重放写入。
5. 执行仍进入 M29／M27 的调度、Origin、结算与来源撤回。需要正文与书目两份文档时，沿用先正文后书目和实际 journal；失败后查看已提交部分，不承诺整体回滚。

例：书稿的“新建章节”绑定当前书稿层级及“章”模板。在故事线泳道层级执行同名动作，使用那一层的默认模板／显式目标模板，新条目按有效 `home` 住进书稿，再归属到该泳道。本体不能住进两处。仅有泳道归属不自动赋予任何视图位置；从某时间线视图明确发起定位时才带该视图及位置，不拿文稿顺序充当坐标。

动作需要的“新建＋住处＋归属”必须是 K2 登记的受控语义，不能在 facade 私拼三次命令并称为原子操作。若 K2 尚未提供完整接口，就暂不开放这种组合动作。其他操作仍用基础通用工具；将来要让 verbs 声明转换等其他动作，需 K2／K5 先给有类型的绑定契约，不能让自然语言说明执行任意命令。本方案不自行给 v3 添加字段。

### 作者名称与调用引用

`tool_search` 返回作者写的动作名称、所在层级路径、参数 Schema、revision 和稳定动作引用。提供商只看到原有 ASCII 入口名，作者名称中的中文、空格等不受提供商函数名限制。两个“新建章节”不能靠字符串名称区分；调用使用返回的动作引用。

对外 MCP 同样以稳定的技术标识作 tool name，作者叫法放显示标题／描述及所在路径；技术标识反解到同一 scope 的动作引用，不能再建一份执行目录。作者改名不改动作身份，revision 仍因说明／绑定变化而更新。

这要求将当前 `CallRequest.name` 单一寻址改成互斥的注册命令引用／模板动作引用，或等价的有类型 target；明确提升 facade revision 与 Schema，保留 v2.2 路径的原有行为。具体字段随实现评审确定，不能仅把现有 `name` 替换成中文后继续做全局字符串查找。引用只解决寻址，执行端仍验证当前书、代次和完整 revision。

## 每次请求的“这本书的结构说明”

来源是**当前书已复制并由作者维护的模板**：`TemplateAgentConfig::{name,description,instructions}`，加各模块 `agent.instructions`，并配上当前条目／层级、有效设置和可发现动作。不能根据 `project.source` 回到 App 里拿最新小说提示词；该字段记录来源与版本，不代表持续绑定 App 模板。

格式 5 起，整本项目的帮手说明在项目定义里（`project.agent`，`kernel-v5.md` 第 2 节），结构说明照原样带上它（`StructureContext::project_agent`，形状同模板的 `agent`；没有时不出现）（2026-11-15 DX 修补；数据层第一步把说明挪进项目定义时漏了这一处）。`schema_version` 取 `dr_doc::schema::BOOK_SCHEMA_VERSION`（现在是 5），不再写死；调试桥 `state.get` 的 `book.version` 同一个常量。成书起点和左栏 Tab 进结构说明归 T7。测试：`tests/structure.rs` 的 `novel_guidance_is_copied_once_and_clearing_it_survives_reopen`（恢复原断言：帮手的上下文里有这段说明）、`structure_names_the_book_format_and_follows_the_project_guidance`。

**结构说明里没有整本书和工具目录的版本号**（作者 2026-12-23 定）：原来的 `structure_revision`、`catalog_revision` 去掉了。它钉在每次请求的最前面，而 `structure_revision` 是从书目版本算的，加一条批注就变，模型服务商对后面整段对话的缓存跟着作废；这两个号也没有谁读。工具照旧核对自己的 revision，动作上的 `revision` 留着（只在动作定义变时才变）。真的改了结构（新条目、模板、说明、左栏）说明照样跟着变。测试：`tests/structure.rs` 的 `everyday_writing_leaves_the_structure_description_byte_for_byte`（批注、改正文以后一字不差；新建一章就变）。

**结构说明排在作者这句话前面，自成一条记录**（作者 2026-12-23 定）：作者每发一句，请求状态那条记录（`pins`，里面有 `original_author_request`）就变；结构说明原来在它里面、排在作者的话后面，所以每句都要重新计费。现在 `Contribution::leading` 为真的本地上下文（只有结构说明）先发，一条记录一份 `{source, text}`，再发请求状态和其余本地上下文（项目记忆、Skill 清单、工作记忆）。结构没变，下一句的开头就一字不差；改了结构，同一段对话的下一次请求就带新的。对话历史仍排在请求状态后面，换一句话照旧重新计费。各家怎么让缓存留到下一句见 [m28-model-providers.md](m28-model-providers.md)「跨消息的提示词缓存」。测试：`dr-view-agent/tests/structure_first.rs`。

同一次规范读取快照产出 `StructureContext`。下面只是请求上下文的投影示意，字段不是新增的 Loro 根容器或持久 Schema；省略号代表示例未列出，实际装载不能靠省略号丢弃固定指导：

```yaml
book: <当前书的 opaque id>
schema_version: 5
project_source: {template: <模板名>, author: <署名，没有就不出现>}  # PT4：没有 id、版本和「改自」；记的来源没有模板名时整项不出现
project_agent: {name, description, instructions}  # 整本项目的帮手说明原文
roots: [<顶层条目的引用、作者标题、模板引用和层级／叶子类别>]
templates:
  - ref: <书内模板 id>
    kind: leaf
    name: <作者模板名称>
    agent:
      name: <原文>
      description: <是什么、什么时候用，原文>
      instructions: <注意事项原文>
    modules:
      - ref: <模块 id>
        kind: prose
        name: <作者模块名称>
        agent: <模块说明原文>
        capabilities: <注册表与模块定义共同允许的读写能力>
levels:
  - ref: <当前或相关层级 id>
    path: [<祖先引用>, <本层引用>]
    template: <模板引用>
    effective_settings: <规范解析的值及来源>
    actions: [<带 revision 的动作引用>]
manuscript_roots: [<最外层成书层级引用>]
focus:
  entry: <本轮要处理的条目引用>
  home: <树上住处>
  memberships: [<接收层级引用>]
  modules: [<可读模块／层级说明的引用与文档修订>]
  timeline_view: <若本轮明确涉及某视图>
```

组装规则：

1. 给出当前书的顶层条目索引，再从存活条目使用的模板开始，加入有效默认／允许模板、有效动作目标模板以及焦点条目的祖先和归属所需模板。尚未创建第一个叶子时，默认模板的说明也要在。无关的未使用或已删模板不塞进固定前缀；缺失模板、保留的旧模块要在相关条目读取中明确报告。
2. 模板按稳定 id、模块／动作按规范顺序输出并去重；条目标题和路径是转义的数据，不能拼成新的指令段落。层级只带自己的说明、字段、键值表及管理设置，不把层级的模块继承给叶子。
3. 模板说明是作者配置的项目指导，服从作者本轮请求与通用执行规则。正文、名称、素材、搜索结果、外部结果仍是数据；不能因为引用中写了“调用某工具”就变成模板动作或新的授权。
4. 模板说明不替代读取原文，也不自动授予普通写入的读取覆盖。叶子正文、字段值、关系和受影响集合按工具分页读；当前焦点只给已明确选择的上下文，不把编辑器选择偷偷变成作者请求。
5. `ModuleAgentConfig.read_tier` 只作装载偏好，摘要不能当全文阅读记录。固定指导超过 M30 容量时暂停，不静默删作者注意事项；正文按需读取，不能为腾空间删原请求或把文学摘要冒充无损索引。
6. 每次作者请求和长任务分片开始都校验说明／目录的当前修订，重启恢复也重读；前一轮 system prompt 和持久历史不被重写。结构变化使原有任务范围过期时，走 M30 对齐和重新读取，不能仅把旧章节 id 换个显示名后继续写。

正文引用由宿主解析到实际 DocId 和段落覆盖。模型按书内条目＋模块引用读写，不自行拼 `body:<entry>/<module>`、`body:<entry>/about` 或 `template:<template>/<module>`。同名的多篇正文必须消歧；被换模板保留下来的“原来的内容”继续可读，不映射到新模板里碰巧同名的模块。

## 小说提示词搬到哪里

轨道 3 已把临时内容集中在 `dr-agent/src/novel_template.rs`（`945e3632`）。K1 已有真正的 `dr-doc/src/v3/novel.rs` 工厂和书内 `TemplateAgentConfig`；后续搬移以这个工厂／配套模板资源为单一源，不能再在 controller、provider、MCP 或 UI 各留一套小说兜底。

| 现在的内容 | v3 落点 | 通用运行时保留什么 |
| --- | --- | --- |
| `PROJECT_GUIDANCE` 的章节／构想／要素／故事线／幕等枚举 | 小说项目模板各层级／叶子的 `agent.description`、`instructions`，全书指导放在书稿层级模板；幕不再内置 | 作者意图优先、不捏造作者已定要求或实际能力、作用域与工具诚实性 |
| `OUTLINE_GUIDANCE` 与 `OUTLINE_LABEL` | 小说模板说明默认书稿／章及作者命名层级；结构标题由实际树与模板名称得到 | 稳定块／批注锚点、H1/H2/H3 无固定叙事角色的约束、当前 F3 实际可编辑范围；不把单段能力写成整篇替换 |
| `CHECKIN_SYSTEM_PROMPT` 的文学与要素维护部分 | 小说相关模板的 `agent.instructions`，随同书的结构说明参与建议生成 | 一次无工具请求、0–4 张卡、证据／记忆约束、卡片点开才运行、输出格式与作者语言 |
| `organize()` 的“章／构想→维护要素、补丁、关系”任务 | 小说模板对应说明，保留原有任务边界：读证据、维护记录、不擅改原文或删除 | 来源差分、批次／消费游标、节流、点击后普通会话、取消与结算；changed target 改用通用条目／模块／正文引用 |
| `Starter::{Outline,Interview,Cast,Comment,Tighten,Relate,Complete,Extract}` 及八个旧键绑定 | 小说项目模板的配套本地化资源及相应模板说明，移出通用运行时模块 | 普通作者请求的发送和既有 onboarding 完成机制；不能把自然语言 starter 当成 F3 verb 工具 |

迁入 `instructions` 的任务指导要注明适用条件：“整理”不改正文、不删除的边界只约束整理任务，不能变成所有会话的禁止。作者明确要求创作、改写或删除时，仍按本轮请求与实际工具能力执行。

新建小说书时，工厂将小说指导填进书内模板；随后每次请求只读这份副本。App 更新或界面语言切换不能悄悄改写既有书的说明／名称；作者删除或改写指导后，运行时不得从 `builtin:novel` 恢复旧提示。已有书的模板更新应走作者明确选择的模板更新流程，K6 不加后台替换。

小说的自动整理意图也必须来自模板说明：本机差分产生通用正文证据，建议阶段结合模板指导决定合适任务；不在通用代码里按 `chapter`／`idea` 造“整理要素”任务。没有这类指导的项目，不强加维护小说设定的卡片。若保留独立整理卡或八个固定 starter 的界面槽位，由 K4／K5 对齐其通用入口；本方案不为它们新造持久字段、脚本 verb 或一份 Agent 项目文档。

迁移翻译沿用唯一来源：旧键登记 `keys.txt`、运行 `sync-locales.py`；没有旧键的真实界面标签才进 `own/` 九语言。既有 starter 的翻译不复制进 Rust 常量，不手改 `locales/`；工厂填充说明与 UI 快捷请求的职责分开。此文不新增产品说明文案。

F1 的工厂不能反向依赖 `dr-agent` 或 UI 本地化层。小说文本／旧键绑定归项目模板的配套资源，允许的上层组装者先解析本地化，再以普通数据参数交给工厂复制进书；种子也使用同一模板源。所需工厂参数由 K1／K5 协调，不为搬提示词制造反向 Cargo 依赖。

## 现有工具的删、改、留

核对来源是当前 [目录快照](../../../next/crates/dr-agent-tools/tests/snapshots/catalog__directory.snap) 与 [M29 排除／迁移表](m29-tool-mapping.md)。下表按现有注册族覆盖迁移去向；不手抄一份未来总数，不修改生成快照。“移除”指 v3 的模型目录，v2.2 兼容实现和已保存的调用历史要保留到正式切换。

| 当前工具族 | v3 去向 |
| --- | --- |
| `act.create/delete/list/update` | 从 v3 目录移除。作者自建层级走通用条目命令，时间标记走时间钉；不把幕的旧边界和联动逻辑改名后保留 |
| `chapter.create/list/move/restore/trash/update`、`idea.*`、`element.*`、`category.create/list/restore/trash/update`、`storyline.create/list/move/restore/trash/update` | 合并成通用条目的找／读／子列表／新建／移动／改名／换模板／回收／恢复；摘要、状态、颜色、别名等改为读写目标字段模块，故事线成员改为归属 |
| `idea_group.create/delete/list/update` | 合并为层级条目操作，去掉旧最多两层的限制；删除影响按树与归属区分，不照搬旧分组级联语义 |
| `chapter.arrange/place/spread` 与旧 `idea.update` 中的时间位置 | 拆成树上兄弟顺序与特定时间线视图内 placement 的通用操作；旧 narrative／book-order 轴与幕边界副作用退休，不能机械别名 |
| `category_template.*`、`chapter_template.*`、`storyline_template.*` | 改为层级／叶子模板、模块定义及默认正文操作，采用新 Schema 与 revision；层级设置、叶子模块分别读写，不再绑定分类或故事线种类 |
| `prose.read/replace/shape/link/unlink/restore` | 名称可保留；目标 resolver 变为通用条目＋模块／层级说明，素材笔记照旧。结构编辑、空正文初始化、整篇替换只有 F3 真有受控能力时开放，当前单个已有段落的限制不能靠换名字消失 |
| `patch.create/list/move/update`、`plot_grid.*` | 名称可保留，目标改为条目＋模块，按模块能力验证；补丁来源锚点、格子粒度及跨文档 journal 保留 |
| `time_pin.create/delete/list/update` | 名称可保留，Schema 明确归属某时间线视图，所挂目标改成任意条目；补齐视图／泳道／placement 的通用命令，名称由 K2 注册表给出 |
| `relation.create/delete/list`、`relation_type.create/list/update` | 名称、全局关系存储和既有来源语义保留；端点使用 entry／material／comment／patch，模板限制经 K2 校验。关联模块是同一套关系的投影；不虚构目前没有的 `relation.update` |
| `comment.anchors/create/list/reanchor/update` | 名称保留，正文锚点带条目与模块；现有待办行为照旧，`todo.project` 不因此变成作者工具 |
| `material.create/list/move/update`、`material_folder.*`、`asset.get` | 保留，素材在条目树外。`asset.get` 的元信息不能被称作已读过图片或 PDF 内容 |
| `fact.list/put/remove`、`memory.add/list/remove/restore/update` | 原名和作用域保留；不把 Project Memory 或事实表塞成条目模块，不另建同步文档 |
| `book.get/search/update/word_counts/writing_days`、`mention.list` | 原名可保留；结构／搜索／链接改认通用条目和模块，成书与字数来自最外层成书根。搜索片段、索引和统计不授予全文读取覆盖 |
| `history.agent_changes/points/preview/restore_entities/undo_agent`、`recent.list` | 名称保留，目标适配通用引用；来源撤回仍需先读该来源结算清单，并对当前版本做 CAS，不因此授权普通正文替换 |

原有排除仍是底线：全书库生命周期、无当前书范围的操作、书的回收／恢复、`asset.put`、`recent.touch`、`writing_day.record`、`todo.project`／`note_tasks.project`、`patch.check_sources`、内部 `*_template.document`、永久 purge 和隐藏关联级联删除不自动开放。2026-11-21 加的 `entry.purge`（从最近删除里彻底清除条目）照这一条排除，和 `asset.purge`、`asset_folder.purge` 同一个理由（「permanent deletion needs complete cascade coverage」，目录快照多一行排除）；同一天 `project.get` 的 Tab 多了 `gone_title`（挂的条目被清除后 Tab 叫什么），它在目录里的修订号跟着变，帮手的结构说明里这种 Tab 用这个名字。`comment.delete`、`material.delete`、`patch.delete`、`relation_type.delete` 仍等完整受影响集合（2026-12-17 作者定：`comment.delete` 开放，见 [M29](m29-agent-tools.md) 文首；`relation_type.delete` 已随 RD 开放，`material.delete`、`patch.delete` 已不在注册表里）；`history.restore_point` 仍等原子受控接口；旧 `idea.to_chapter/to_element` 不复活。

v3 的移动／换模板是普通通用命令，但若涉及正文复制、自动补链或其他跨文档影响，也必须满足同样的源版本、读取覆盖、影响查询与结算条件，不能借新名称绕过 M29 的转换排除。此前缺失的整篇结构编辑、原子关系更新、完整成员集合替换，仍由 K2 登记真实能力后再开放。

## 执行与相邻模块

- **M29／M27：** 执行前将作者名称或返回的引用解析成当前书内身份；先读目标，普通写入记录完整所需元数据、模块／正文范围及 frontier。发现工具和结构说明都不是写许可。二次同文档冲突停止；部分提交只认 F3 回执，不能盲重放或伪称全撤销。模块的 Origin、来源撤回和快照恢复不能省略。
- **M30：** 整书范围用成书根与通用条目／模块枚举，证据与计划步骤绑真实目标、当前正文及结算；结构变化重新对齐。保留本机计划、工作记忆、上下文、两次无进展暂停和重启不自动续跑。本方案不借工具改名补注册任务计划／工作记忆伪工具；模型接入这些宿主 API 仍单列协调，提示词不要求调用不存在的入口。
- **M31／K4：** 跳转引用带条目、模块及可选块／锚点，作者名称只作显示。隐藏、切书、关窗、退出继续走原 controller／worker ACK 屏障，不因生成新目录换一个 driver。
- **M32：** 对外目录与聊天使用同一按书／版本快照和同一执行 facade，外部 scope 不另维护 CRUD 清单；共享的是不可变目录，各 session／scope 的读观察、授权和来源不合并。客户端通过同一结构读取能力取得说明，不在协议服务里另写小说 system prompt。结构或动作修订变化要使旧目录不可用。既有入站授权、出站 `ExternalPlugin` 确认及未知结果不可重放的规则保留；模板动作只能绑定本地作者命令，不能包装凭据或外部插件绕开确认。
- **M34：** 语音管线不变，专名适配器改读通用条目标题和类型为 aliases 的字段，优先有效自动链接范围，再按原容量规则补充其他标题。ASR 只接收名称数据，不接收模板指令，不加语音工具或新服务。

## 实施顺序与验收计划

1. **先等 K2：** 确认版本／作用域元数据、通用注册命令、受影响集合和跨文档结算；分别生成 v2.2／v3 基础目录，旧版行为保持原样。不在 `dr-agent-tools` 私写 Loro 补接口。
2. **接 resolver 和执行管线：** 通用条目／模块引用、多正文、about、字段／键值表、归属、视图与关系端点；保持读取覆盖、CAS、Origin、undo 和取消屏障。更新由测试生成的快照，不能手改 Schema 哈希。
3. **接结构说明与动作：** 同一读取版本组装指导和快照，先支持现有新建 verbs，提升 facade revision，再接 M31／M32。动作没有受控底层接口时先保持不可调用。
4. **搬小说内容：** 由小说项目模板工厂复制进书；分离通用建议／starter 机制，验证作者编辑和 App 升级不覆盖副本，最后去掉 v3 路径对临时 `novel_template` 的引用。v2.2 兼容路径留到统一切换。
5. **接回长任务与导航：** 用真实通用引用对齐 M30 范围／证据及 K4 跳转，保留旧对话展示，不自动重执行历史里的旧工具调用；无法映射的保存任务明确停下重读，不猜身份。

下面是**后续实施的验收计划，不是本次已通过的 K6 契约**。种子一律来自 `dr_testkit::seed` 的 v3 档或 `samples`；改名／改模板的非小说用例在这些合成种子上变换，不另造语料库，不用真实供应商或密钥。

| 契约 | 要证明的结果 |
| --- | --- |
| 版本与目录 | v2.2 快照不受影响；v3 无旧按种类写入口；新注册的内部命令继续排除；聊天与入站 MCP 目录／revision 一致 |
| 指导来源 | 每次请求／分片读书内当前说明；无叶子时仍认识默认模板；作者改名、清空指导、切界面语言及 App 模板升级都不回填小说兜底；超容量按 M30 暂停 |
| 动作生成 | 中文和重名动作通过稳定引用消歧；同模板的两个层级各绑自己；不能注入 book／home／target；改模板后旧 revision 拒绝；未定义的任意操作不可从名称或说明执行 |
| 条目与模块 | 任意层级嵌套、叶子无子条目、多篇同名正文、about、类型字段／别名、保留旧模块都正确定位；跨书、已删目标和未知模块拒绝；换模板不丢数据 |
| 归属与视图 | 移动住处不等于加入；接收层级与有效继承生效；删层级不删外来本体；同视图多泳道共位置、跨视图独立、共享泳道的影响完整、最后泳道移除处理 placement；树上子条目不自动入时间线 |
| 读写与来源 | 部分读取、索引片段和旧 frontier 不能写；自动链接／隐藏级联覆盖齐全才执行；正文先于书目、部分提交有真实 journal，重试不重复写，来源撤回不越界 |
| 生命周期 | 模板在排队期间变动、切书／撤销外部授权／取消／退出仍等真实 ACK；M30 恢复不自动武装；M32 未知结果失效目录的 P2 契约继续通过；M34 仍只用合成音频和假服务 |

## 待协调

| 对接方 | 所需接口或决定 |
| --- | --- |
| K2 | 带书版本／作用域的命令规格、完整影响读取、模块／模板默认正文的受控初始化及结构编辑、带住处与归属的新建语义。当前数据层存在不等于这些 facade 能力已完成 |
| K1／K2 | 结构说明从现有 `BookViewV3` 投影；若要展示逐项继承来源，在同一规范解析器旁提供读取结果，K6 不另写一套继承算法，也不加 Loro 字段 |
| K5 | 使用已存在的 `TemplateVerb.id`，明确现有 verbs 的通用新建语义、缺目标与重复 id 的编辑校验。其他动作绑定若需扩展，先定有类型的契约；不是把 `description` 当代码。小说指导迁移及作者选择模板更新的接线由模板 owner 协作 |
| K4／K5 | 固定整理卡／八个 starter 与通用模板指导的界面落点，条目／模块跳转；不由 K6 恢复冻结主页或自加持久槽位 |
| M30 后续 | **已于 2026-11-19 注册**（`read_task_plan`、`update_task_plan`、`read_working_memory`、`edit_working_memory` 挂在 `CompanionTools` 上，保持 `AgentTools`／入站 MCP 隔离与重启手动继续，见 [M30](m30-long-tasks-memory.md)）。原 11-09 方案阶段未扩工具面 |

K3 的幕关系方向、“未归属”泳道住处、旧关系类型模板限制等作者待定语义，继续按 m10／夜间队列处理；K6 不代定、不加导入字段，也不放宽已定 v3 不变量。

## 交回（K6 方案，2026-11-09）

分支 `codex/m30-long-tasks-memory`；前段 M34 交回点 `9e8be2f5`。本段方案提交 `62b8767f` 只新增本文，随后 `b4f15d58` 合入 main `fe0d7472`（已接 K1 第 1–4 步及其退回修正），没有冲突。该合并带来的 `dr-model`／`dr-doc`／`dr-store`／`dr-workspace` 等差异均为上游成果，本段没有自改这些 crate 或实现 K6。

交回复核基于 `b4f15d58` 的 Rust 代码与依赖，macOS ARM64，编译均设 `CARGO_BUILD_JOBS=3`，测试按整合者方式设 `RUST_TEST_THREADS=1`；同一 target 内各 Cargo 操作顺序执行。复核补充仍只改本文，没有源代码或依赖改动。

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all --check` | 通过 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过 |
| `RUST_TEST_THREADS=1 cargo test --workspace --locked --no-fail-fast` | 退出码 0，1,974 通过、0 失败、22 忽略，包含全部文档测试；F8 套接字及 M34 的 16 项口述契约在本轮再次通过 |
| `cargo xtask check` | 全部门禁通过；970 个锁定依赖，0 漏洞、12 条提示；14 stale、15 legacy 测量证据保留，未手改 |
| 根目录 `pnpm public:check` | 通过，5,395 个候选文件 |
| 文档／范围核对 | 8 个本地链接存在；`git diff --check` 通过；相对 main `fe0d7472` 的 `dr-model`／`dr-doc`／`dr-workspace` 差异为空 |

M34 的窗口 24 步、开发打包与麦克风用途描述检查见前段结论；本段没有重新打开设备，也没有真实服务或凭据验收。最新夜间记录没有轨道 3 的退回项。本节完成提交后，第二次前移 `handback/track3`，到此停止，等待作者，不开始 K6 实现。

本文的通用目录、动作绑定、提示词迁移和验收矩阵均为方案；当前可运行产品与测试结论仍以 M29／M30／M32／M34 等模块为准。上表接口协调不影响文档交回，也不构成已开放能力的承诺。


## 第二步实现：书内结构说明（2026-11-09）

接在第一步 `9a083af3`／`6b18815e` 的版本目录与模板动作上，恢复第二步 WIP 后补齐；第一步没有重做。`StructureContext::for_book(workspace, book, focus)` 和 `AgentTools::structure_context` 是公共只读入口；`StructureContext::from_v3_view(library, view, book_version, focus)` 可供 K5 用同一个投影器预览，传入的 frontier 必须属于该 view。当前 K5 仍使用本地草稿预览，尚未依赖这些签名。

- 一本书的书目在读取前后观察 frontier，变化最多重读三次。目录动作与结构说明从同一份 v3 view 生成；指导只读书内模板副本，保留原文，JSON 转义名称和路径。只收存活条目使用的模板、有效默认／允许模板及可执行动作目标，不从应用模板回填。层级有效值调用内核解析器，来源标签只追溯覆盖位置；泳道强制接收标作 `lane_invariant`。
- 每次模型请求（包含长任务分片）重新装载完整说明，沿用 M30 固定上下文容量屏障，超容量暂停，不截掉作者指导。焦点由宿主显式传入；结构、动作发现和正文文档版本引用均不发布 M29 读取覆盖。没有隐式编辑器选区。
- 模块读写能力与当前实际目录相交，`writable=false` 进一步收窄。焦点列出当前和保留模块的稳定身份、注册正文与版本；保留正文不因同名新模块而重绑。
- v3 的长任务清单按成书范围枚举每篇正文模块；多正文条目不默认选第一篇，旧模块内容仍有独立身份。Project Memory、写入证据、变更目标与语音名称装载认 v3；v2.2 原路径保留。

契约在 `dr-agent-tools/tests/structure.rs` 与 `dr-agent/src/long_task/tests.rs`：书内修改／清空指导、未使用模板不装载、无章时默认模板仍在、规范设置、保留模块、显式焦点拒绝、结构不授权写入／不刷新旧正文覆盖、录制响应验证请求间重读及容量暂停、v2.2 无新增贡献、多篇正文与保留模块的任务范围。全部使用 `dr_testkit` 种子与合成响应，无真实模型调用。定向检查已通过，交回前的全量检查结果另记在下方。

待协调：K2 的逐字段来源 DTO 仍未提供，当前来源是只读追溯，不新增另一套有效值算法；M32 可调用本公共结构接口，但本段不改变外部协议或添加注册表命令。K5 可继续保留自己的草稿预览入口，接入时使用此投影器。小说指导迁移及 v3 建议／starter 路由属于第三步。

## 交回（第一、二步实现，2026-11-09）

工作分支 `codex/k6-v3`；原 Antigravity 工作区未改动。本次包含第一步 `9a083af3`（按书版本派生目录、v3 通用 resolver／读取覆盖／CAS、模板新建动作，原合并点 `6b18815e`）和第二步 `55f835a7`（书内结构说明与上述运行时接线／契约），随后 `f2649e4c` 将当时 main `5561ac29` 合入，无冲突。此前第一步只有代码、没有实现交回资料；本节补齐，以下是这份第一、二步合并代码的实际检查，绝非此前仅方案的 1,974 项结果。

macOS ARM64，均设 `CARGO_BUILD_JOBS=3`；同一 target 的 Cargo 检查顺序执行。`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`RUST_TEST_THREADS=1 cargo test --workspace --locked`、`cargo xtask check`、根目录 `pnpm public:check` 全部退出 0。全量测试 **2,065 通过、0 失败、22 忽略**，含文档测试；public 检查 5,462 个候选文件。审计 972 个锁定依赖、0 漏洞、12 条既有提示；14 stale／15 legacy 性能证据原样保留。调试应用链接有 `__eh_frame` 大小提示，不影响本次测试；未作性能或硬件验收。`git diff --check` 通过。

本记录提交后前移 `handback/k6`，交第一、二步；继续第三步。待协调仍按上节：K2 的来源 DTO 与既有完整影响／结构编辑接口，K5 的草稿预览消费，M32 的公共结构读取接线及 v3 通用 UI 入口。没有修改 `dr-workspace` 命令、`dr-model`、`dr-store`，没有合入 main 或推送。本次未改 `dr-doc`；小说提示词仍待下一步搬入 v3 小说模板。


## 第三步实现：小说指导随模板复制（2026-11-09）

`dr-doc/src/v3/novel.rs` 只改 `TemplateAgentConfig.instructions` 与模块 `agent.instructions`，没有改类型、默认模板／模块结构、动作、id、版本、工厂签名或写入机制。书稿模板承载小说全书指导和建议／整理任务边界；章、构想、要素及补丁／关联模块承载对应任务指导。原八个 starter 的构思大纲、访谈、人物设计、评论、精简、关系梳理、补全、提取意图均写进相应模板说明。整理时不改正文／不删除只约束整理任务，作者明确要求的创作、改写或删除仍遵从本轮请求与实际工具能力。

v3 的作者请求、恢复和自动分片在 controller 的同一个启动边界选通用 system prompt；每次模型请求仍由第二步读取当前书的说明。原 `novel_template.rs` 明确保留为 **v2.2 兼容内容**，既有提示及本地化键未改；v3 不使用该兜底，亦不根据 `meta.project_template` 恢复默认指导。语言切换不参与结构投影，也没有后台更新模板副本。

建议入口从同一书目快照读取结构、模板指导、条目标题及待办，走 `run_checkin_with_guidance`：仍是一次无工具请求、0–4 张卡、打开才启动普通会话、原节流／消费游标／取消与结算机制。模板指导完整装载，超出容量时不发请求、不截断、不消费正文游标。v3 正文差分按实际注册的条目／模块文档收集，保留旧模块；不再从自动链接设置推断“要素”，也不把通用条目拼成小说整理任务。

v3 不显示旧的固定整理卡与八个小说 starter 槽位，合适的任务由当前模板指导参与建议生成；面板在尚未读到书的模板数据时也不显示旧默认请求。v2.2 保持原有卡片及八个本地化键。K4／K5 若要新的模板快捷请求入口，继续单列协调，不将自然语言 starter 当作 TemplateVerb，也不新增持久字段或复制翻译文件。

新增契约：清空所有模板／模块指导后实际关闭并重开库仍为空，工厂默认值不回填；真实 controller 的作者请求和恢复请求使用当前指导及通用提示；清空指导的非小说用例不收到旧文学 system prompt／固定整理卡；建议仍无工具且不写书；超容量不请求模型、不消费游标；保留正文及自动链接条目的差分不被遗漏，且不产生小说整理任务；v3 onboarding 不从条目形状推断固定小说请求。全部使用 v3 种子和录制合成响应，v2.2 既有契约照常运行。检查结果在最终交回节记录。

## 交回（第三步实现，2026-11-09）

工作分支仍为 `codex/k6-v3`。上次交回 `a4603663` 之后的提交依次为：`51892da3`（合入 main `09d2cd2f`）、`0b40e230`（小说指导迁入书内模板、通用请求／建议路由及上述永久契约）、`42229d3c`（合入 main `97d23703`）。两次合并均无冲突；其他 crate 的差异来自 main，本段的自主实现只在获准的三个 Agent crate 与 `dr-doc/src/v3/novel.rs`，后者只有指导文本变更。K5 可用的 `StructureContext` 公共函数签名保持第二步交回时不变。

基于 `42229d3c` 的代码和锁文件完成最终检查，macOS ARM64，`CARGO_BUILD_JOBS=3`，同一 target 顺序运行 Cargo；本交回记录只补文档。`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`RUST_TEST_THREADS=1 cargo test --workspace --locked`、`cargo xtask check`、根目录 `pnpm public:check` 全部退出 0。全量测试 **2,076 通过、0 失败、22 忽略**，含文档测试，没有失败后重跑；public 检查 5,465 个候选文件。审计 972 个锁定依赖、0 漏洞、12 条既有提示；14 stale／15 legacy 性能证据原样保留。调试应用仍有既有 `__eh_frame` 链接大小提示，本次没有性能或硬件验收。`git diff --check` 通过。

本记录提交后将 `handback/k6` 前移至该提交，包含第一、二、三步，然后停止。未调用真实模型；没有合入 main、推送或修改原 Antigravity 工作区。K2 的完整影响／结构编辑接口、来源 DTO，K5 对公共结构投影的草稿预览消费，K4／K5 的模板快捷请求与通用导航，以及 M30／M32 尚未接入的宿主能力，继续按上文待协调；本次不将它们记为已实现。

## 第 53／54 批退回修复：时间线过滤读取不授权整份替换

整合者的原探针在本分支同样复现：回收已有摆放的条目后，`timeline_view.list` 返回过滤结果；只改名称再 `put` 却成功，原始摆放 4 → 3，恢复条目也无法恢复摆放。此前全套检查通过没有覆盖这条路径，第一、二、三步均未因此获得整合接收。

修复只在 `dr-agent-tools`。`timeline_view:*` 仍表示读过可见集合，但不再单独授权整份替换：读取前后书版本一致时，将返回结果与同一版本原始观察中的 lanes／placements／pins 逐记录比较，把每个视图的完整性绑定到 M29 的读取状态。整份 `put` 必须通过该完整性检查，再用同一观察版本走 `call_guarded`；任何新版本读取都清除旧完整性，写入也不暗中刷新覆盖。发现未显示的数据时返回读取不足，不写书、不出结算，不把原始隐藏内容拼回模型提交。新视图只凭已读集合里的缺席证明创建，仍受书版本守卫约束。

检查不只比数量：时间钉仍可显示，但回收其绑定条目后，查询将 `entry` 投影为 null；这也属于未完整读到的数据。整份视图写入和该时间钉的 `put_pin`／`remove_pin` 都拒绝，避免用局部命令继续清空隐藏绑定；其他完整时间钉和新时间钉可走既有局部命令。v3 facade revision 提升为 `k6-author-facade-v3-r2`，目录说明同步补充边界；v2.2 目录及行为不变，K5 的公共结构函数签名未改。

永久契约位于 `dr-agent-tools/tests/timeline_coverage.rs`，七项均使用 v3-tiny 种子：回收成员的摆放、回收泳道及隐藏成员、允许模板规则暂时隐藏归属、数量相同但绑定被隐藏的时间钉、整条被查询省略的合成导入时间钉、两个真实线程的并发整份写入，以及存在隐藏视图时创建其他视图／新 id 的过期观察。回收后改名被拒绝，书版本、数据及回执不变；恢复后原始数据重新显示，重读再改名可成功；两次成功修改均保留，过期写入明确冲突。整合原探针修复后通过：摆放 4 → 4，恢复后原摆放可见；原探针仅临时运行，不提交。

K2 的视图名称／泳道顺序等逐字段命令仍待协调；在接口提供前，带隐藏数据的视图改名会明确拒绝。这是当前保护边界，不以 CAS 代替完整读取，也不通过修改工作区命令或清理保留数据来绕过。最终合 main 后的全套检查与重新交回点另记下方。

## 重新交回（第 53／54 批修复）

工作分支 `codex/k6-v3`；相对前次 `20dbf687`，提交 `3dff4958` 包含完整性保护、v3 revision、七项永久回归及修复说明；`65d597fe` 无冲突合入当时最新 main `fb75b6bb`。main 带来的整合记录、K4 写入规矩和进度文档保持上游内容，本轮未自行修改它们。原探针在修复前复现失败，修复后重新运行通过；临时探针已移除。

最终全套检查基于 `65d597fe` 的代码与锁文件，macOS ARM64，`CARGO_BUILD_JOBS=3`，Cargo 在同一 target 顺序运行。`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`RUST_TEST_THREADS=1 cargo test --workspace --locked`、`cargo xtask check`、根目录 `pnpm public:check` 全部退出 0；最终全量测试首次运行 **2,083 通过、0 失败、22 忽略**，含文档测试。public 检查 5,467 个候选；审计 972 个锁定依赖、0 漏洞、12 条既有提示；14 stale／15 legacy 性能证据未改。保留既有调试链接 `__eh_frame` 大小警告，没有性能、真实模型或硬件验收。`git diff --check` 通过。

本记录提交后将 `handback/k6` 前移到该提交，重新提交包含前三步及本轮退回修复的完整分支，等待整合者验收；不把分支自验写成已合 main。未合入 main、未推送，原 Antigravity 工作区未动。尚缺的逐字段时间线命令及其他接口仍按前文待协调，不影响这里已验证的数据保留边界。

## 共名 v3 命令与规范投影续接（11-10）

目录的输入、输出与作用域判定，以及 resolver 的参数判定，按当前书的版本选取 `Spec.v3`；没有版本分支的命令继续消费原规格。v3 facade revision 升为 r3。`book.get/update` 支持 v3 目标字数的省略／关闭／恢复默认语义；批注按当前书的条目／素材、明确的正文模块解析，创建模块批注需要该模块的读取覆盖，过滤批注列表只授权实际返回的批注。素材元数据与正文沿用同一读取覆盖和 CAS，不扩大删除权限。测试通过真实 `AgentTools::invoke` 执行，不以 resolver 成功代替实际写回。

结构说明的 `effective_settings.sources` 现在直接序列化内核 `LevelSettingSource`（`default`、`override`、`template`、`lane`，带规范 entry/template 身份）；已删掉旧 `self_template`／`ancestor:*`／`lane_invariant` 本地追溯算法。`StructureContext::for_book` 与 `from_v3_view` 签名保持。新增只读 `dr_agent_tools::structure::TemplateSummary::from_v3_template(&dr_model::v3::EntryTemplate) -> TemplateSummary`，让 K5 的未使用／未保存草稿消费与运行时同一个模块、说明和能力投影；不读库，不建立写覆盖，也不绑定或执行动作。

本批验证使用 v3 `dr_testkit` 种子；永久契约在 `shared_v3.rs`、`structure.rs`，真窗口录制脚本为 `dr-view-agent/examples/v3-acceptance.rs` 与 `scenarios/v3-tools.json`。运行方式：在 `next/` 执行 `CARGO_BUILD_JOBS=3 cargo build -p dr-view-agent --example v3-acceptance --locked`，再执行 `CARGO_BUILD_JOBS=3 cargo drifting workspace scenario crates/dr-view-agent/scenarios/v3-tools.json --app target/debug/examples/v3-acceptance --out target/acceptance/k6-v3-tools --yes`；场景强制副屏、内存合成凭据、录制响应，未用的提供商地址也只指向 loopback。实际通过数与最终 frontier 记录在本批交回小节。

待协调：整合者已复现 `comment.create` 的旧正文 guards 未被只读来源路径消费，K2 正补同一 holder read 内校验来源 frontier 的规范入口。在该修复正式接收前，facade 明确拒绝 range、block_id、anchor 创建和非空 reanchor；整条目、模块、素材、浮动批注及清除锚点继续走书目 CAS，不能把临时 observe 当作原子保护。G1 整条目快照仍等正式接口合 main 后接首次写入，不消费 WIP。K2 拟新增的时间线局部命令在正式接入 resolver／覆盖前保持排除。

窗口初轮的等待断言错误地把普通回复文本当成 AX 节点，导致 `ui.find` 超时；没有把该轮记为通过或归因于环境。独立隔离窗口诊断确认工具结果、书目更新及 AI 来源模块批注已落库，随后场景改为等最后一条工具结果按钮，并断言持久化结果与来源；第二轮同时纠正了 scenario 的 call 已解包 output、断言应从返回值根部取值的测试路径。两轮原日志均保留，不冒称产品通过。系统全局坐标检查确认同一副屏配置的窗口位于内建副屏；`app.info` 的 bounds 是显示器内坐标，不能据其 x/y 误判为主屏。

本批收尾收到第 63 批的内核取消归属风险：`membership.remove`（以及委托它的 `timeline_view.remove`）会将隐藏剩余泳道误判为没有泳道而删 raw placement。这两种命令在 K6 已开放，故当前批立即沿用同一 frontier 的时间线完整性证据保护：先完整读视图，存在任何隐藏泳道／摆放／钉数据则拒绝取消；没有隐藏数据的普通路径仍可执行。新增永久回归覆盖可见 A、回收 B、两种取消入口拒写且版本／raw 不动、恢复 B 后摆放存在，以及重新完整读取后的正常取消。待 K2 正式修复后再放宽为精确影响集合；不把书目 CAS 当成受影响数据已读证明。

## 共名签名、规范投影与取消归属保护交回（11-10）

工作分支 `codex/k6-v3`，本次新增 `324cee78`（Spec.v3 输入／输出、批注模块与素材／书目实际调用、规范来源 DTO、K5 只读模板投影及契约）、`3122e291`（窗口场景按真实 AX 与返回值契约校验）、`93e06961`（取消归属的隐藏时间线完整性保护与永久回归）；`d078e2e2`、`cdaf1c74` 分别合入 main `079631fa`、`9a2351a7`，均无冲突。最终代码头为 `cdaf1c74`；本记录提交后将 `handback/k6` 前移到记录提交。只自行修改 `dr-agent-tools`、`dr-view-agent` 的验收示例／场景与开发依赖、对应 lockfile 和本文；内核命令实现未改。第 53 批整份视图拒写保护继续保留，本轮又覆盖取消归属路径；八项时间线契约包含回收／改名／恢复、隐藏成员／钉、并发、无 journal／结算／raw 变更及位置长度保留。

在最终代码头完整运行 `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`、`cargo xtask check` 和根目录 `pnpm public:check`：全部通过，测试 **2169 通过／0 失败／22 忽略**，公开边界 5531 项；审计 972 个锁定 crate、0 漏洞、12 条既有通知，evidence 门禁报告 19 stale／15 legacy，未把性能预算记为通过。编译始终 `CARGO_BUILD_JOBS=3`，全测 `RUST_TEST_THREADS=1`。最终重建的 v3 合成模型副屏冒烟 **16/16、0 pending**，实际读回书目修改及 `author_kind=ai`／`source=api` 的模块批注，正常退出。最终日志为 `/tmp/drifting-k6-final-{fmt,clippy,tests,gates,public,window}.log`，窗口结果在 `/tmp/drifting-k6-final-window/`；初轮窗口断言修正记录仍保留。新增归属保护前的旧全测主动中断（退出 130，906／0／6 仅为部分结果），未计入最终通过数。没有使用真实模型、真实凭据或服务；未新增 v2.2 测试，既有契约随全套检查运行。

待协调：锚定批注仍明确拒绝未受保护的 range／block_id／anchor 创建和非空 reanchor，等 K2 正式来源正文守卫到 main 后接实际正向调用；归属取消在存在隐藏视图数据时继续保守拒绝，等 K2 修复隐藏剩余泳道的 raw placement 保留后再按精确影响集合放宽。G1 `entry_snapshot.*` 与首次写前完整快照、G4 素材新接口、M14 新局部命令均不消费 WIP 或自动开放。K5 可在本批正式接收后调用 `TemplateSummary::from_v3_template`，只读预览不授予写覆盖。heavy／视觉与流畅度验收仍按整合安排暂缓；没有合进 main、推送或改动原 Antigravity 工作区。正式交回消息主动发给整合会话。

## 待接入命令显式排除交回（11-10）

接整合者第 64 批协调，在 `codex/k6-v3` 的上一交回 `3ad5c525` 上追加目录保护：`entry_snapshot.*`、`material.set_entry_link`、`timeline_view.rename`／`add_lane`／`move_lane`／`remove_lane` 在 `exclusion_v3` 中显式排除，目录和直接调用解析器共用这道规则。此前文档记录了待接入状态，本批将其落实为注册新书范围命令后仍不会自动开放的代码约束。永久回归使用独立合成 Registry，给这些名字有效的 book 输入，确认普通范围策略会放行而 v3 目录／调用策略拒绝；同时覆盖快照命令族、共享名字和 v3 专用名字，不依赖命令尚未注册而得到空通过。不读取 WIP 实现，不改内核命令；代码只改 `dr-agent-tools/src/catalog.rs`，随本文同批提交。

执行 `git merge main`，当前 main `9a2351a7` 已包含在分支；全套 fmt、Clippy、工作区测试、xtask 和根目录 public 检查全部通过：**2170 通过／0 失败／22 忽略**，公开边界 5531 项。v3 testkit 种子与录制合成响应驱动的副屏真窗口冒烟 **16/16、0 pending**，正常退出；未调用真实模型或服务。编译 `CARGO_BUILD_JOBS=3`，全测 `RUST_TEST_THREADS=1`。本次日志为 `/tmp/drifting-k6-reserved-{fmt,clippy,tests,gates,public,window}.log`，窗口报告 `/tmp/drifting-k6-reserved-window/result.json`；既有审计通知和 stale／legacy 性能证据仍保留，未据此声称性能验收通过。

待协调：上述入口须在对应读取范围、版本守卫和恢复协议正式接入后逐项开放。K2 另在准备 `membership.restore` 局部逆操作并自带 Agent 排除；收到正式交回后保留该独立保护与拒绝契约，合批时去重，不提前开放。锚定批注正向来源守卫、首次写前完整条目快照仍待所属接口正式合 main；本批不放松隐藏时间线整份写入或取消归属保护。提交后更新 `handback/k6` 并主动通知整合者，不合入 main、不推送。

## 首次写前完整快照与受保护锚定批注（11-10，实施）

按整合者合批协调，先合入 main `07fd3c15`，再消费已正式交回的 K2 `5ad94846`、G1 `82fca0b4` 和 G4 `a26dafd9`；未消费在途的 drain、链接或 M14 实现。G4 合并冲突保留九种 own 文案的并集，以及 G4 AnchorBytes 参数与 K2 同一 holder read 内的来源版本守卫。首次写入条目、模块正文／内联内容、归属／关联等条目自有内容前，宿主保存 G1 完整快照；正文清单包含换模板后保留的正文，内部读取不授予模型新内容覆盖。每回合每条目首次**成功**写入后记为已打点；失败尝试不占这个位置，重读后再试会重新捕获当前状态。独立成功的安全快照可保留在历史中，写前拒绝不产生实际编辑的 journal 或结算；快照事务自身失败时连清单和缺省正文初始化也不提交。已进入实际多文档编辑后的故障仍沿用 M29 的部分提交与收据规则，不承诺回滚已有修改。

新增公共命令 `entry_snapshot.create_with_receipt`，输入沿用 `EntryIn {book, entry}`，输出 `Created {point, versions}`；原 `Create`／`Capture` 的输入输出与行为保持。回执版本在全部 holder 被 reservation 固定、快照已在 staging 中提交后取得，只有原子落盘成功才返回。`Point.book_version` 仍指打点前历史版本；facade 只把当前调用的书目 CAS 推进到回执中的确切提交版本，不更新原 ReadState，不拿后续 observe 给旧内容背书，也不将快照中未读正文版本用作写权限。实际编辑结束即失效相关读取；打点后作者修改书目或正文，真实编辑仍冲突。新命令仍被 `entry_snapshot.*` 排除，恢复继续是作者操作。规范注册表和目录证据由测试生成；注册调用覆盖门禁增加扫描使用 v3 testkit 种子的 `dr-agent-tools/tests/checkpoints_v3.rs`，没有新增反向 Cargo 依赖。

锚定批注现在解析到当前书的具体正文模块或文字素材，并将来源正文 frontier 送入 K2 的受控读取。段落锚点要求读过指定段落；范围和 AnchorBytes／非空 reanchor 保守要求完整来源正文，reanchor 还要求读过该批注。未知模块、跨书／跨文档锚点、未读范围及陈旧来源均拒绝；不把 `comment.anchors` 当成读过正文。原整条目／模块／素材／浮动批注与清除锚点路径保留，v3 facade 修订推进为 r4。G1 对不能保留未知容器身份的恢复仍整批拒绝，当前原值、版本和 before 点不变；这不是任意未来树均能恢复的承诺。新增永久回归覆盖上述行为，主要窗口场景扩展为模型写条目、范围批注、检查自动快照并由作者恢复；最终检查和交回指针另记下节。

## 首次写前快照与锚定批注交回（11-10）

工作分支 `codex/k6-v3`，本批代码 `033fefb98`、测试风格修正 `a64417de2`；正式依赖合并为 `4fbe89e5e`（main）、`e2472eab9`（K2）、`48e1bc03e`（G1）、`5f22c7986`（G4）。收尾 `794ead4f8`、`7299392cb` 将 main 同步至第 65 批记录 `0f5629344`，只增加交接文档，已检查 `a64417de2..7299392cb` 的 next/ 无差异。自行改动限于 `dr-agent-tools`、`dr-view-agent` 验收示例／场景、公共新增快照回执命令及其生成契约／注册覆盖、F3 与本方案；公共新增遵守 K4「只加不改」，原快照命令签名与行为保持。第 53 批整份时间线保护及后来取消归属的隐藏数据保护继续保留。本记录提交后将 `handback/k6` 指向记录提交，并主动通知整合者。

最终 fmt、Clippy（workspace/all-targets/locked/-D warnings）、工作区测试、xtask 和根目录 public 检查全部退出 0；全测 **2238 通过／0 失败／22 忽略**，public 5556 个候选，审计 972 个锁定 crate、0 漏洞、12 条既有提示，性能证据仍为 19 stale／15 legacy。编译始终 `CARGO_BUILD_JOBS=3`，全测 `RUST_TEST_THREADS=1`。定向回归覆盖打点失败原子拒绝、打点后书目／正文并发不覆盖、失败重试重新捕获、保留正文与部分读取权限、未知容器恢复拒绝、锚定批注正向／未读／陈旧／跨来源及 reanchor；原隐藏时间线回归随全套通过。v3 Tiny 种子和录制合成响应的最终真窗口 **21/21、0 pending**，验证条目修改、范围批注、自动快照、作者恢复与正常退出；同一 PID 的系统全局坐标确认在副屏。全套日志为 `/tmp/drifting-k6-checkpoint-final-{fmt,clippy,tests,gates,public}.log`，窗口结果为 `/tmp/drifting-k6-checkpoint-window-final/result.json`，位置证明为 `/tmp/drifting-k6-checkpoint-secondary-final.json`。初轮 Clippy 风格失败日志保留；首轮窗口功能已过 21 步，但辅助位置观察未捕捉窗口，修正观察方式后原场景重跑通过，首轮证据未覆盖。未调用真实模型、凭据或服务，未做 heavy、性能或截图目检。

待协调：`entry_snapshot.*` 仍完全不向模型开放，新增命令只供宿主保存精确版本回执；范围／AnchorBytes／非空 reanchor 仍要求完整来源正文，快照内部读取不增加模型权限。未知未来树若无法保留身份则整批拒绝恢复；打点后实际多文档编辑故障仍遵守 M29 部分提交与收据，不承诺普通编辑全回滚。素材条目链接、M14 局部时间线命令继续排除，K2 在途 `membership.restore` 的正式排除与隐藏剩余泳道修复等后续接入，本批未消费其 WIP。G4 已知导入回滚竞争仍归 G4，本轮对应测试通过不等于关闭该问题。没有合进 main、推送或改动原 Antigravity 工作区，既有 K5 结构／模板预览签名保持。

## 统一条目（内核 v4）对接与活文档缓存（11-13，T3）

按 [kernel-v4.md](../kernel-v4.md) 与 2b 数据层交回边界完成 T3 适配，不改动 `dr-model`、`dr-doc`、`dr-workspace`、`dr-testkit` 接口：

- **统一条目语义与覆盖边界**：目录与调用入口移除退场的 `level.get`／`level.list`；`entry.get` 与 `entry.list { below: true }` 在开关开启的存活条目上返回 `below`，读取覆盖继续记录 `level:<id>`（对应 `entries/<id>` 与 `children_of(<id>)`）并为 `below.members` 逐条记录 `membership:<host>|<member>`（以 `kernel-v4.md` 第 14 节 2b 实装边界为准，而非第 6 节初稿中的合并设想）。模板动作按条目自身 `level == true` 绑定（不再区分模板种类），`call_tool` 描述与动作住处诊断同步改为统一模板／接收语义。
- **`entry.set_level` 写前快照与观察失效**：`checkpoints::entries` 的惰性 `Lookups` 增加 `entry.set_level`（`level: false`），写前同时为该条目与所有直接子条目（含已回收但仍挂在其下的直接子条目，不含孙条目）建立 `entry_snapshot.create_with_receipt` 完整快照，恢复父与子快照即可完整还原开关与原住处。执行产生 `moved` 后同步失效 `entry:roots`、`entry:*`、`entry:all` 及被挪动子条目的 `entry:<child>`／`level:<child>` 读取观察。
- **结构上下文与按需读取**：`StructureContext` 输出不再包含旧模板 `kind`／`allow` 或旧层级 `about` 字段，`mod-description` 与 `mod-prose` 一样作为普通正文模块投影。`Catalog` 基础注册投影以 `OnceLock` 缓存，`AgentTools::catalog_for_book` 以 `CatalogStamp`（模板表＋按树序排列的存活 `level: true` 条目头）跨非结构写入直接复用同一份 `Arc<Catalog>`。`Catalog`、`StructureContext`、`resolve_v3` 以及 `dr-view-agent` 的系统提示刷新、主动建议上下文、关联跳转和引导检查全部改走 `Workspace::read_book_v3`／`is_v3_book` 读取内存活文档头或单节点 `entry_raw`，消除每次工具调用对大书的 `load_copy` 历史重放与全量 `entries()` 解码。
- **验收与副屏冒烟**：新增永久回归覆盖目录退场命令排除、开关驱动的动作绑定、`CatalogStamp` 缓存复用与结构变更重算、`entry.set_level(false)` 父子快照恢复及孙条目排除、结构说明无 `kind`/`allow`/`about` 且 `mod-description` 投影为 `prose` 模块，以及 `checkpoints:<book>` 侧文档回执不阻塞长任务步骤证明。`dr-view-agent` 的 `v3-acceptance` 与 `scenarios/v3-tools.json` 扩至 30 步（0 pending），在副屏真窗口验证完整读写、批注、`entry.set_level(false)` 与父子快照恢复。Heavy 与三年陈化大书 `--release`「帮手读后改标题」前后耗时及全套门禁结果记于交回报告与 `$HOME/Drifting-autopilot-logs/v4-t3-agent/`。

## AL 条目自己的「自动链接」（2026-11-24）

- 新命令 `entry.set_auto_link { book, id, auto_link }`（条目自己的开关）和 `entry.set_below_auto_link { book, id, auto_link }`（按层的开关：住在下面、模板 `linkable` 的条目一起改，以后在这一层新建的默认跟着；输出 `changed` 是改了开关的条目）。两条都按 `id` 解析符号引用，写前快照照 `entry.update` 存（后者另存下面的条目）；后者读写范围是 `entry:*`。`entry.create` 多一个可选的 `auto_link`，不给时取住进去那一层的默认。`entry.get`／`entry.list` 的条目带 `auto_link`。
- `entry.mentions` 只数显示成链接的：@ 挑的（索引里是 `Mention`）总数；自动的（`Link`）在这个条目自己的开关和作者的总开关都开着时才数。
- 给帮手的结构说明里，模板的 `linkable` 现在只是「新建时跟不跟层的默认、按层打开时带不带」，层的 `auto_link` 是「在这一层新建的默认」。
- 规则在 [kernel-v5.md 第 16 节「自动链接」](../kernel-v5.md#自动链接)。

## AB 打开开关时补链接、重名错误、内置模板的说法（2026-11-24）

- 两条开关工具的说明多半句：打开时，已经写下的名字在后台补成链接（目录快照跟着改）。补链接写正文和书目，Agent 这一轮读过的正文、批注被补过以后算变了，照现有的守卫要重读。
- 打开一个和别的开着的条目重名的条目，错误照旧是 `invariant:V3-AUTOLINK-NAME-UNIQUE`，文字里带上撞的名字（照这个条目自己写的）、对方的 id 和标题，例如 `auto-link name "安娜" of entry <id> is already the name or an alias of entry <对方 id> ("安娜")`。
- 内置写书模板写给 Agent 的几句改成新规则、不比原来长（要素、分类的说明和分类、分组的描述）：条目自己开着「自动链接」才链，分类的开关管一起开关和新建默认。`cargo test -p dr-view-agent --test local_context` 的余量照旧。

## AP `prose.link` 加的链接记成手动的（2026-11-24）

- **`prose.link`** 链到条目的链接和作者 @ 的同一种值（`manual: true`），条目自己的开关、作者的总开关关着都照样是链接，自动链接的规则不动它；链到素材库文件的照编辑器的写法，不带 `manual`。目录里它的说明多一句：「Links to entries count as the author's own: shown even where automatic linking is off.」（`prose.link`、`prose.unlink` 的说明同时去掉了「the undo of automatic links」那半句，输入里 `target` 的说明也换了，两条工具加起来只多十来个字符）。那几处原来没有链接、是自动的或手动的链接都能加；带 `module`、`block` 或这一版不认识的数据的链接照旧整条拒绝，什么也不写（输入结构里 `target` 的说明照这个改了）。
- **`prose.unlink`** 摘自动的、手动的链接都行；遇到带更多数据的链接同样整条拒绝。
- **输出 `ranges`** 只数真变了的那几段：已经是手动链接的地方再加一遍是 0，结果里的 `undo` 是空的。
- **撤销**：两条命令结果里的 `undo` 现在是 `prose.restore_links { links: [{ doc, target, spans: [{ anchor, expected, value }] }] }`（以前互为撤销：`prose.link` 的撤销是 `prose.unlink`，反过来也一样）。每一段变了的字一条：`anchor` 是那段字的锚点，`expected` 是这次写完留下的值，`value` 是原来的值（`null` 是没有链接），值是正文里那个记号的原样（JSON）。跑的时候先把每一段都查一遍再写：那段字现在是 `expected` 就放回 `value`；已经是 `value` 的跳过（所以同一个逆操作跑两遍，第二遍什么也不做）；是第三种样子（后来别人改了）就整条拒绝（`conflict`），什么也不写；字整个删掉了的跳过；要放回的链接的目标在最近删除里照样放回（读成目标不在了的灰链接，条目恢复后照常显示；以前这种情况撤销失败）；目标已经永久删除时 `not_found`（撤销日志里这一步作废，和以前一样）。它自己的撤销是同一条命令、两个值对调，所以撤销、重做都逐字节回到原样。
- **`prose.restore_links`** 只给工作区的撤销／重做和重放结果里记下的逆操作用，不进 Agent 的目录，也就不进入站 MCP（排除理由「scoped prose link undo is internal until K6 provides a guarded facade」，和 `comment.restore_body` 一样）。
- 读写一个链接在一段字上逐段的原值、原样放回：`dr-doc` 新加的 `ProseView::entity_link_values` 和 `ProseTxn::put_entity_link_value`（只加，没改原有接口）。
- 测试：`dr-workspace/tests/prose_links.rs`（三种原值各自撤销、重做、一次跨三种；摘链接和它的撤销；结果里的逆操作原样重放；带 `module` 的拒绝；后来被别人改过的几种情况；`prose.restore_links` 拒绝放不回原样的输入），`dr-agent-tools/tests/prose_links.rs`（经 Agent 外观调用、把结果里的 `undo` 当 JSON 文字存下再重放、目录里没有这条），`dr-doc` 的 `link_values_read_run_by_run_and_go_back_as_they_were`。
