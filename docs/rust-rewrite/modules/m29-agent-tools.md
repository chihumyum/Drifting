# M29 帮手工具

> 2026-12-29（发版前修复，TPL-005、AGT-062）：现在注册表 **175** 项，以 `next/crates/dr-agent-tools/tests/snapshots/` 下的两份目录快照为准。
>
> - **自定义模块首发关着，Agent 也不提它。** `dr_shell::v3::custom_templates_enabled` 关着时，目录里没有建、改、删自定义模块的命令，工具说明、系统提示和能力清单里都不出现它；`project_template.list`、`get`、`save` 也一起收起：开放 **104**、排除 **71**（`catalog__directory.snap`）。书里已经有的自定义模块，读和写字段的值照旧。开关打开时是 `Catalog::with_custom_modules()`：开放 **118**、排除 **57**（`catalog__custom_modules_directory.snap`）。规则见 [custom-modules.md](../custom-modules.md)。
> - 多了一条 `project_template.restore`：把一份「我的模板」放回被整份换掉之前的样子，只给对话里的「恢复」用（见 [M31](m31-agent-panel.md)「恢复这一轮删改的」），不进目录。

> 2026-12-17（M31 回复里的位置链接）：`prose.read`、`entry.search` 给的 block id 也是 Agent 回复里指向段落的链接地址：`drifting:entry/<条目>/<正文模块>#<block id>`，几段写 `#<第一段>..<最后一段>`。系统提示词教模型这样写（`dr-view-agent/src/prompt.rs`），工具说明不变（它也发给外部 MCP 客户端，那边点不了）。见 [M31](m31-agent-panel.md)「回复的字能选、能复制；位置链接（2026-12-17）」。
>
> 2026-12-17 作者定（r1217 AG2，对照 0.1 补回两样）：
>
> - **Agent 能删批注。** `comment.delete`（0.1 的 `delete_comment`）对应用内 Agent 和入站 MCP 开放。条目的快照里没有批注，所以删掉的、改掉的批注在对话里取回：那一轮的改动后面有「恢复」（见 [M31](m31-agent-panel.md)「恢复这一轮删改的」）；清单项的批注照旧删不了，要删正文里那一行（报错里说 "delete the line"）。当时注册表 174 项，开放 118、排除 56（下面 11-15、11-16 写的数是那时的）。
> - **Agent 能看素材库里的图片和 PDF 页。** 应用内 Agent 自带一个工具 `view_asset`（0.1 的 `view_material`，不在注册表里，也不给入站 MCP）：按名字或 id 找素材库里的图片或 PDF，图片整张、PDF 一次最多 4 页（`pages` 写 `"3"` 或 `"2-4"`），缩到长边 1600 px 的 JPEG，另发一次看图请求给当前模型，模型回的字作为工具结果的 `answer`。当前模型看不了图时不发请求，工具结果直接说看不了。怎么发、哪些模型看得了图见 [M28「看图请求」](m28-model-providers.md#看图请求view_asset2026-12-17)。
>
> 回归：`dr-agent-tools/tests/review_regressions.rs` 的 `the_agent_deletes_a_comment_after_listing_it_and_leaves_relation_rows_untouched`、`tests/checklist_v5.rs` 的 `the_agent_cannot_delete_a_checklist_items_comment`、`tests/catalog.rs`；`dr-view-agent/tests/view_asset.rs`、`dr-agent/tests/look.rs`。

> 2026-11-13 内核 v4：`level.get`、`level.list` 退役，并进 `entry.get`、`entry.list {below}`；新增 `entry.set_level`（关开关前对条目和每个直接子条目各存一个写前快照）。给帮手的结构说明里没有 `kind`、`allow`、`about`，有 `level`、`linkable`、`lane`；报错和工具说明不再把当前格式叫「v3」。见 [kernel-v4.md](../kernel-v4.md) 第 6 节和第 14 节 T3。
>
> 2026-11-15 内核 v5（T7）（下面这段是 11-15 那一批的记录，现在的数见最上面。）：当时注册表共 125 项，外观开放 94 项基础工具、明确排除 31 项（修订标识 `k6-author-facade-v5-r1`），开着书时外加该书层级绑定的模板动作 `action:<book>/<level>/<template>/<verb>`。`material.*`、`material_folder.*`、`todo.*` 退役；开放项目定义（`project.get`／`project.update`）、左栏 Tab（`tab.put`／`tab.remove`／`tab.move`）、成书序列（`book.sequence`）、媒体模块与摆法（`module.put_media`／`module.remove_media`／`module.set_arrangement`）、素材库与素材夹（`asset.list`／`get`／`rename`／`move`／`trash`／`restore`、`asset_folder.list`／`create`／`rename`／`move`／`trash`／`restore`；`asset.purge`、`asset_folder.purge` 继续排除）和画布坐标（`layout.get`／`layout.put`／`layout.clear`，写入 `layout:<book>` 侧文档并保持 `LAYOUT-DOC-QUIET`）。批注与待办统一为 `comment.*`（无种类、无优先级，带 `part` 指明「哪一处」）：`comment.update` 去掉 `priority` 参数，对清单项来源批注解决／重开要求先读批注和所在正文（`prose.read`），写入去正文打勾／去勾并留写前快照；清单项改字或删除由命令层拒绝（须改或删正文对应行）；Agent 经 `prose.replace`、`prose.restore`、`module.set_prose` 写条目正文后自动把最新 TODO 标记与清单行重投至 `comment.project`（`comment.project`、`comment.delete` 仍排除）。`prose.link`／`prose.unlink` 支持链到 `asset`（按文件名或 id 解析素材库文件）。`StructureContext` 版本号随 `BOOK_FORMAT_VERSION`（`5`），新增 `project_agent`、`project_book`、`project_tabs` 及超过 32 个层级时的 `levels_by_depth` 按深度／模板计数摘要；动作绑定按 `accept` 判住进（`home`），并用 `adds_membership` 区分住进 `parent` 与挂到 `host`。写前 `entry_snapshot` 覆盖媒体与摆法写入、条目批注写入、文件与素材夹改名／移动／移入最近删除所触及的活条目，以及 `entry.set_level(false)` 跟着进最近删除的全部活子孙条目。见 [kernel-v5.md](../kernel-v5.md) 第 2、6–12、16、18 节。
>
> 2026-11-16 内核 v5（PT4）：注册表 **133** 项，外观开放 **98** 项、排除 **35** 项。新开放 `project_template.list`、`project_template.get`、`project_template.save`；同族的 `edit`、`working_copies`、`update`、`remove`（以及以后的 `import`、`export`、社区命令）按名字排除。`save` 的外观 Schema 没有 `book`、`credit`；覆盖一份模板要这一轮读过它（读取记在每轮的 `templates`：id → revision，不绑书目版本），过期是 `conflict`，两次停。见 [kernel-v5.md](../kernel-v5.md) 第 18 节「PT4 交回」。
>
> 2026-11-16 内核 v5（DV）：工具描述跟着两条新规则改了：`tab.put` 只挂层级条目和成书序列，挂视图被拒（`TAB-MOUNT-VALID`）；`timeline_view.add_lane` 写明泳道是开着「收别处的条目」的条目、只开层级的被拒、泳道上只有挂着的；`entry.move` 的 `index` 一律是文件夹里的手动先后、搬家不上刻度；`timeline_view.remove_lane`／`delete` 离开最后一个视图时只把挂着的先后写回归属；`timeline_view.restore_fields` 去掉了 `child_order`。结构说明里 `project_tabs` 的挂视图的旧 Tab 读作 `mount_valid = false`，`lane` 只对开着「收别处的条目」、在视图里的条目为真；内置「写书」幕轨道写给帮手的说明改成「挂在它上面的条目」。目录快照（`dr-agent-tools` 的 `catalog__directory.snap`、`dr-workspace` 的两个 registry 快照）重新生成。见 [kernel-v5.md](../kernel-v5.md) 第 18 节「DV 交回」。
>
> 2026-11-16 T7b：帮手能写清单行。`module.set_prose` 的段落多三项可选的 `list`（`bullet`／`ordered`／`task`）、`list_level`、`checked`（只在 `task` 上），`prose.read`／`module.read_prose` 读出同样三项，读出来原样写回什么都不变；改了字的段落就地改，块 id 不变，所以清单项的批注 id 不变、批注的字跟着那一行。写了清单行以后照旧由执行器投给 `comment.project`（`tasks: []`，数据层从正文读清单），写 `checked` 就是解决、重开；写前快照照旧。MCP 走同一个执行器。工具数不变。见 [kernel-v5.md](../kernel-v5.md) 第 12、18 节。
>
> 2026-11-19（M30 计划与工作记忆工具边界）：`dr-agent-tools::AgentTools` 保持不变，仍只提供 `tool_search` 与 `call_tool` 两个入口（目录严格投影 F3 注册表与当前书模板动作，供应用内帮手和入站 MCP 共享，目录快照与工具数不变）。绑定当前聊天会话的 `read_task_plan`、`update_task_plan`、`read_working_memory`、`edit_working_memory` 与 `ask_user` 一同挂在 `dr-view-agent::tools::CompanionTools` 上，不进 `Catalog`、不对入站 MCP 暴露。见 [M30](m30-long-tasks-memory.md) 文末。
>
> 2026-12-24（草稿）：`write_draft`、`edit_draft`、`read_draft` 挂在 `CompanionTools` 上，不进 `Catalog`，入站 MCP 也看不到。它们只写对话自己的草稿，不动书，见 [M27「草稿」](m27-conversation-schema.md#草稿)。系统提示词叫模型把作者没叫它写进书里的长文字（提案、提纲、另一种写法）放进草稿，回复里只说草稿里有什么；作者叫它写进书里的照旧直接写。同一次还教了素材和批注的链接：`[名字](drifting:material/<素材 id>)`、`[文字](drifting:comment/<批注 id>)`，并要求读过或改过的东西在回复里第一次提到时写成链接。
>
> 2026-12-13（Skill）：`skill.*` 整组不进 `Catalog`；Agent 读 Skill 用 `CompanionTools` 上的 `read_skill`，只在这本书开着 Skill 时出现。见 [skills.md](../skills.md) 第 9 节。

交回状态：分支 `codex/m29-agent-tools`；最后实现提交 `4d55f081`（本行交回记录单独提交）；此次审查修正由第二十五批接收（交回记录 `44357606`）。结构化正文编辑、转换的完整守卫、隐藏记录级联删除和历史恢复点仍需要 F3 后续接口，当前能力与差异见下文。

2026-11-08。实现 M29 任务书（`handoff/m29-agent-tools.md`，已随过程文档清理删除，在 git 历史里），接在 [M27](m27-agent-runtime.md) 的工具执行器和 F3 注册表上。旧版逐项对照见 [工具映射表](m29-tool-mapping.md)。

## 做了什么（大白话）

- 模型只收到 `tool_search` 和 `call_tool` 两个入口。搜索按名称和说明返回分页结果、输入输出格式、读写类别和修订号；说几个词就行，中文英文都行（「新建条目」「create entry」「读正文」），最对得上的排在前面，只沾一点边的不列；实际能力从 F3 注册表生成，没有第二份手写工具清单。
- 对象可以用 id、名称或已有别名定位；同名而无法唯一确定时返回歧义，不替作者选。正文也能用对象种类和名称定位。所有定位都限制在本次运行的书里。
- 正文读取给各段的字、版本和批注标记，每段只给一遍；要整篇改（`edited_text`）的时候带上 `projection: true`，另外给一份可编辑文本，里面有 H1/H2/H3、稳定段落标记和批注标记。不改文本就不触碰 Loro；改一个已有段落时生成最小的精确替换，交给现有 `prose.replace`。
- 写入要求本会话、本作者回合读过对应对象和正文范围。没读就写的，拒绝时说清楚该用哪个工具读。读取版本过期时返回冲突，模型必须重新读；`prose.replace`、`module.replace_prose` 指明了段落的，只看那一段：作者在别的段落接着写不算冲突。同一个目标在一回合内冲突两次，运行时结算错误后停止，不继续请求模型；外部 Agent 没有「回合」可停，每次都是普通的冲突，重新读就能再写，连接不断。
- 写入仍由 F3 和 M27 记录来源与结算。`history.agent_changes` 配合 `history.undo_agent` 按来源撤回，不重跑原工具。

当前注册表共 136 项，外观开放 110 项、明确排除 26 项；完整名字、排除原因和格式修订哈希由快照测试生成。旧版当前清单实际有 97 项，映射表按这个实数逐项核对，不沿用任务书中的约数。

## 定下的事

**读取内容和读取版本一起成立。** 正文在 holder 的一次读任务中取得段落和版本。元数据查询前后分别观察所有涉及文档；版本不同就重新读取，最多三次。F3 的规范缓存随 holder 提交同步失效，并用缓存代次阻止竞态填充；派生搜索和统计结果不获得正文或实体写入授权。

**读过一本书不等于读过书里所有对象。** 屏障记录对象、完整集合和正文段落的覆盖范围。部分正文只允许修改已读段落；链接和恢复等可能跨范围的操作要求完整正文。正文与同名元数据使用不同覆盖标记。新版本的读取会清除旧版本的覆盖范围，不会用新版本号替旧内容背书。会话结束时清除观察，取消后尚未退出的读取线程也不能重新发布观察。

**按来源撤回读取的是结算清单。** `history.agent_changes` 只授权撤回同一个 session／turn 的来源，不代表已经读过其中正文或实体，不授权普通修改。撤回时仍对涉及文档做 CAS，并由 F3 再检查字段或正文自原 Agent 写入后没有别人修改；不符合的部分保留并报告冲突。这一来源操作与基于正文内容的替换使用不同屏障。

**CAS 在实际写入处检查。** `Workspace::call_guarded` 把预期版本送入 holder，在修改前比较 Loro frontiers，因此编辑器或同步在模型思考期间的修改也受保护。新建正文先检查父书版本，后续写入只允许覆盖本次创建的初始版本；它仍遵循下述多文档边界。冲突次数按 holder 报告的实际文档累计，换工具名或改用多文档调用不会重置次数。工具修订号另行检查，避免工具定义变化后沿用旧输入约定。

**创建关系只接受新身份。** F3 的 `relation.create` 允许传入 id，可能重写可见列表未返回的隐藏关系。Agent 外观在定位和写入前拒绝任何带 `id` 属性的调用，包括空值；模型看到的 Schema 也移除并明确禁止该属性。无 id 的正常创建仍由 F3 生成身份。`chapter.create` 新增 `narrative_order` 后，目录修订号由新说明和 Schema 自动改变；旧修订调用在创建正文或书记录之前拒绝。

**多文档调用沿用现有事务边界。** 每个文档在自己的写任务里检查并提交；后一个文档冲突时，前一个可能已经提交。外观不会自动重试整个写调用，M27 从持久化结算记录补齐已经发生的修改。这不是跨文档原子事务，也不声称它能回滚全部已完成部分。

**懒加载不改变提供商回放。** `ToolExecutor::describe` 为调度器解析 `call_tool` 的实际读写类别和策略；模型收到和回放的调用外壳保持原样。读操作仍受 M27 的并发上限约束，写操作独占，写入一旦开始就等到结算。没有新增本地写入权限档或确认开关。

## 接口与外壳里的挂接点

- `dr_agent_tools::AgentTools::new()`：交给 `Runtime::new` 作为工具执行器。M31 负责运行生命周期，M32 直接复用此对象。
- `catalog()`：注册表派生的目录；`search(Search)`、`manifest()` 和 `directory()` 给发现、快照或 MCP 使用。完整目录不附加到模型初始工具说明。
- `invoke(workspace, book, actor, CallRequest)`：同步共享入口；运行时在工作线程执行，MCP 也必须离开 UI 线程。`CallRequest` 包含 `name`、`arguments`、可选 `revision` 和仅用于 `prose.replace` 的 `edited_text`。
- `forget_session(session)`：连接结束时清理读取观察。M27 在运行结束、进入的写入结算之后自动调用 `ToolExecutor::finish_session`；MCP 连接拥有者也应调用。
- `prose::project` / `prose::plan`：投影与单段落替换计划。批注来自同书 `comment.list`，只挂接精确文档和可确定的段落；仅有游标的批注保留文档标记，不猜段落位置。
- F3 最小新增接口是 `Workspace::observe`、`Workspace::call_guarded` 和 `WritePreconditions`。没有新增命令或修改注册表输入格式；普通 `Workspace::call` 保持原调用方式。另修正了 `prose.read` 的正文／版本一致性，以及相同查找和替换内容产生无效写入的问题。
- `ToolOutput::Error` 结算结构化错误，`ToolOutput::Stop` 结算后结束运行。错误码 `read_required`、`conflict`、`conflict_limit` 可供 M31/M32 展示或处理；本地写入来源仍是 `Actor::Agent { session, turn, .. }`。

## 正文范围与待协调

1. F3 目前只有既有段落的精确替换、链接、解除链接与恢复，缺少可保留富文本的结构编辑命令。当前可编辑投影支持一次修改一个已有段落的文字；段落标记、批注标记和 H1/H2/H3 层级必须保持。新增／删除段落、调整层级、格式、嵌入内容和向空段落插入会明确拒绝。请 F3 提供按稳定 block id 和版本执行的结构／富文本编辑接口，再扩展此投影。
2. 精确替换沿用 F3 的删除加插入语义：未触碰内容保持，替换范围内的富文本标记以及为插入选取的相邻锚字符按该命令处理。当前不是可任意编辑的无损富文本 Markdown。未编辑投影的往返则逐字节保持原 Loro 快照。
3. F3 的 `history.restore_point` 在写入前创建历史标签，缺少标签与 CAS 写入的原子挂接点；暂不向 Agent 暴露。`history.undo_agent` 的来源撤回仍可用。请 F3 把恢复点的标签和版本检查收进同一个受守卫操作。
4. 级联清除涉及已隐藏的关系或已回收对象时，不能用只返回可见对象的列表冒充完整读取。实体永久清除暂不暴露（2026-12-17 作者定：`comment.delete` 已开放，见文首；`material.delete`、`patch.delete` 已不在注册表里，`relation_type.delete` 已随 RD 开放）；只读过批注不能授权永久删除指向回收站对象、因而不在 `relation.list` 中的关联。请 F3 提供带版本的准确受影响对象查询，再开放相应级联。逐项状态见映射表。
5. F3 第十轮的 `idea.to_chapter` 与 `idea.to_element` 暂不暴露。转章节会解绑幕和时间钉，需要准确受影响集合的读取覆盖；转要素需要完整源正文读取，并在取得源副本时检查其版本，不能只守卫写目标。自动补链还可能写入其他正文，需要相应覆盖、版本检查、部分提交结算与来源撤回。当前先在发现和执行入口排除，不能通过关闭自动补链让测试通过。
6. 旧版工具中缺失的结构编辑、关系更新、原子故事线成员替换等不在这里另造存储路径；能由现有命令组合的保留组合方式，其余交 F3。M32 只能导出本目录实际提供的能力。
7. 账号、模型、外部插件和生图不由此作者域目录代办。M28/M31 管模型连接，M32 管外部插件，M33 管付费生图。
8. 第二十七批预审要求把 M19 的 `note_tasks.project` 视为内部派生状态维护，与 `todo.project` 一样明确排除。核对 `3c44e1bf` 时该注册命令和素材任务投射消费者尚未合入，因此本次先固定排除规则，现有 136 / 110 / 26 数量及生成快照保持原样。局部测试注册一个带 `doc` 作用域的同名写操作，验证它不会因可识别作用域自动开放；公共外观回归验证素材经过 `prose.shape` 或完整 `prose.read` 后，该调用仍在派发前拒绝，正文、书文档及 Agent 收据不变。待 M19 源实现合入后，再用其真实输入补 TODO 及关联不变断言，并由目录测试生成新增排除项。
9. M19 的 `task_todos` 来源处理由其所有者修复：保留 `BookChanged.origin`，不能把 Agent 的 `material.update`、`history.restore_entities` 或 `history.undo_agent` 恢复旗标当作作者启用，进而以 `Actor::User` 写入未读正文或批注。仅隐藏 update 参数不能覆盖历史入口。当前分支尚无该消费者，不能声称已完成这三条编辑器回归；合入时必须同时验证三种 Agent 入口不产生无归属投射，作者菜单启用与作者撤销仍正常。若未来支持 Agent 投射，需要完整读取、版本守卫、来源收据和按来源撤回，不直接解除本次排除。

## 验收

契约证据均为 Rust 测试；注册表派生目录使用 insta 快照，由测试生成，不手改快照。种子与正文只取 `dr_testkit`。

- 假驱动完整跑通工具搜索、按名称定位、读正文、修改一个段落、按来源撤回；每次模型请求只有两个发现入口，实际写入仍按写工具调度。
- 同一段正文两次遭遇并发作者修改，第一次要求重读，第二次停止；没有第五次模型请求，也没有失败 Agent 写入的结算记录。
- tiny / lite 种子的正文不改往返逐字节一致；覆盖稳定 block id、H1/H2/H3、Unicode、转义、批注定位和被拒绝的结构修改。
- 注册目录和修订号、输出外壳、分页搜索、按名称与别名解析、歧义、跨书拒绝、实体及正文读取范围分别断言。
- `dr-testkit/tests/workspace_guarded.rs` 的 8 项 F3 守卫测试检查陈旧元数据、正文和编辑器写入、新文档创建、损坏版本、真实无操作以及恢复点被拒绝时不落历史标签。测试放在已依赖工作区的测试套件，避免 `dr-workspace` 反向依赖 `dr-testkit` 形成热重载不支持的依赖环。
- `tests/review_regressions.rs` 用真实批注、关联和已回收章节证明：Agent 只读批注后不能删除它，恢复章节后原隐藏关联仍原样存在；两个新转换即使读过源正文也不能发现或执行，所有文档和收据不变，自动补链保持开启；旧 `chapter.create` 修订不创建任何文档，新修订能创建指定叙事位置。
- `tests/relation_identity.rs` 用真实隐藏关联验证：指定已有 id、全新 id、空字符串或 null 都在写前拒绝，原关系端点、类型、书文档字节和收据不变；省略 id 的创建仍可成功。目录 Schema 与执行限制一致，内容修订号随之变化。
- 第 27 批预防性边界增量：`catalog` 的局部注册测试固定 `note_tasks.project` 的维护命令属性，`tests/review_regressions.rs` 验证发现和正文读取后直接调用仍不可用。这不替代尚待 M19 合入的真实投射、关联及编辑器来源回归。

第 27 批边界增量定向运行 `cargo test -p dr-agent-tools --lib --test catalog --test review_regressions --locked`，13 项通过，含 2 项新增回归；原目录快照复验通过且未变化，同一组目标的 `cargo clippy --locked -- -D warnings` 通过。下述 1720 项全量结果属于此前已接收的 M29 审查修正，不是尚未合入的 M19 投射验收。

本次审查修正的 macOS 全量测试 `RUST_TEST_THREADS=2 cargo test --workspace --locked` 通过：1720 项通过、0 失败、22 忽略，其中工具外观 33 项、F3 守卫 8 项均通过。全量运行后，热重载门禁发现 `dr-workspace` 到 `dr-testkit` 的反向测试依赖；8 项守卫测试原样迁到 `dr-testkit`，删除该依赖并更新锁文件，未再改生产代码或测试断言。迁移后的 8 项测试以 `--locked` 定向复验通过。

迁移后再次通过 `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo xtask check` 和 `pnpm public:check`；热重载依赖环已消除。审计为 0 个漏洞、12 条现有依赖提示；14 份已有性能证据仍陈旧，本次未重测或刷新。

## 代码位置

- `next/crates/dr-agent-tools/`：生成目录、定位、投影、执行器与契约测试。
- `next/crates/dr-agent/src/tools.rs`、`runtime.rs`：懒加载调度、结构化错误、第二次冲突停止和会话结束清理。
- `next/crates/dr-workspace/src/guard.rs`、`cx.rs`、`workspace.rs`、`commands/prose.rs`：holder 内版本守卫和一致读取；M29 没有另增注册命令。
- 旧版依据：`drifting-workspace-tool-runtime.ts`、`tool-registry.ts`、`drifting-write-*.ts`、[工具发现](../../agent-runtime/tool-discovery.md) 与 [域 CRUD 事务协议](../../agent-runtime/domain-crud-transaction-protocol.md)。
