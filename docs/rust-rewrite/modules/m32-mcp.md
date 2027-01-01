# M32 MCP

> 2026-12-17 作者定（r1217 AG2，对照 0.1 补回）：
>
> - **外部 MCP 工具有了 0.1 的四档和持续授权。** 设置里每个外部工具旁边选「只读 · 自动 / 只读 · 询问 / 写入 · 询问 / 禁用」（新工具是「写入 · 询问」）；Agent 调一个要问的工具时，确认卡除了「拒绝」「仅这一次」，还有「本会话允许」「本项目允许」；设置里「持续授权」列出还有效的授权，每条能「撤销」。只存在这台设备上、不同步（0.1 也是）。见下面「外部工具的档位与持续授权」。
> - **入站目录跟着 M29 开放 `comment.delete`**（外部 Agent 也能删批注；清单项的批注照旧只能删正文那一行）。现在注册表 **174** 项，开放 **118**、排除 **56**；下面 11-15 写的 94 项是那时的数。
> - **应用内 Agent 能看素材库里的图片和 PDF 页**（`view_asset`，见 [M28「看图请求」](m28-model-providers.md#看图请求view_asset2026-12-17)）。它是应用内 Agent 自带的工具，入站目录里没有：外部 Agent 那头没有我们这边的模型可问。

> 2026-11-19（外部审计保留核查与非破坏性分页）：确认本机外部审计日志（`local_state` 的 `agent.external.sessions`／`agent.external.events`）永久保留在用户本机且随书彻底清除（`book.purge`）一并删除，不做自动裁剪。`Runtime::recover_external()` 与 `Journal::reconcile()` 改为按 256 行分页扫描，已结清（`Closed`／`Interrupted`）会话在恢复时直接跳过不读事件表，崩溃遗留的 `Open` 会话仍完整核对每一页回执与连续序号；同时新增 `dr_agent::{external_sessions, external_events}` 与 `AgentController::{external_sessions, external_events}` 只读分页接口（最新会话优先游标分页、按书过滤、事件按 `after_seq` 分页）。另确认 M30 新注册的四个会话级计划／工作记忆工具只挂在 `CompanionTools` 上，入站 MCP 目录不变且外部 `ExternalScope` 直接调用一律拒绝。见 [M27](m27-agent-runtime.md) 文末。

**2026-11-17，RD。** 入站工具从共享目录读取 `relation_type.*` 和 `relation_row.*`。关系查询返回定义和左右两组条目的行，创建配对返回落到的行 id。批注与关系描述可附条目链接。入站合成测试覆盖建配对、扩行、记录读取及删行。

> 2026-11-15 内核 v5（T7）：入站 MCP 继续直接复用 `AgentTools` 生成的同一份目录，不另建工具表。基础目录同步更新为格式 5 的开放工具（当时 94 项；2026-12-17 开放删批注后是 **118** 项，以 `dr-agent-tools/tests/snapshots/catalog__directory.snap` 为准）（新增 `project.*`、`tab.*`、`book.sequence`、`module.put_media`／`remove_media`／`set_arrangement`、`asset.*`、`asset_folder.*`、`layout.*`；`comment.update` Schema 移除 `priority`；`prose.link` Schema 允许 `asset` 目标），继续排除已退役的 `material.*`／`todo.*` 以及 `asset.purge`、`asset_folder.purge`、`comment.delete`、`comment.project`。开着书时附加的模板动作随格式 5 按 `accept` 判住进（`home`）并用 `adds_membership` 区分「住进」与「挂到」。`dr-mcp/tests/inbound.rs` 已补齐格式 5 入站目录与 Schema 一致性回归。
>
> 2026-11-16 内核 v5（PT4）：入站目录跟着 M29 多了 `project_template.list`、`get`、`save`，没有导入、导出、编辑模板（`edit`、`working_copies`）和改名、删除；服务说明（`get_info` 的 instructions）末尾加了通用规则 `dr_agent::guidance::PROJECT_GUIDANCE_RULE`。回归：`dr-mcp/tests/inbound.rs` 的 `project_templates_reach_mcp_through_list_get_and_save_only`。

> 2026-12-29（首发不提自定义模块）：下一段说的这些工具，首发（`custom_templates_enabled` 关着）都不列，`project_template.list`、`get`、`save` 也不列；打开的书里已经有自定义模块时，只多列读写值的那五条。没有打开书时的目录跟着 App 的开关（`Host::with_catalog`）。

> 2026-11-24（CM4b 条目模块自定义：Agent 的工具）：入站目录跟着 M29 多了我的模块的 `custom_module.list`、`get`、`create`、`update`、`rename`、`save_as`，和条目里自定义模块的值的 `module.read_custom`、`set_custom_value`、`add_custom_item`、`remove_custom_item`、`move_custom_item`；导入、导出、删除、存进我的模块（`adopt`）、谁在用（`uses`）、对一遍抄本（`sync_copies`）和社区都不在目录里，调了回「not in Drifting's author-tool catalog」、一笔不写。我的模块的写入走应用内帮手同一条路（改之前这一轮要读过、读过以后没变），模块过同一个校验器，不合格时错误带位置。服务说明里的通用规则 `PROJECT_GUIDANCE_RULE` 现在点名自定义模块的「写给 Agent」。回归：`dr-mcp/tests/inbound.rs` 的 `custom_modules_reach_mcp_through_the_agents_tools_only`。细节见 [K6](k6-agent-tools.md) 和 [M44](m44-custom-modules.md) 的「Agent 的工具（CM4b）」。

> 2026-11-21：0.1 里连过外部 Agent 的作者，换成新版以后不用重新连。之前只有 0.1「注册表以前的那个书库」的连接接得上，本机书库和账号书库的连接都断了；现在三种都接得上，各自只看得到自己主人的书库里的书。见下面「0.1 各书库的外部 Agent 连接」。

交回状态：分支 `codex/m32-mcp`，实现提交 `0f3a1dc6`，本提交补记交回。入站、出站及设置验收已完成；全量检查中的书架超时与通过的串行复验见「验收」，真实客户端和 Windows 原生运行仍见「待协调」。

2026-11-08。实现任务书（`handoff/m32-mcp.md`，已随过程文档清理删除，在 git 历史里），复用 [M27](m27-agent-runtime.md) 的调度与结算、[M29](m29-agent-tools.md) 的唯一作者工具目录，以及 [M31](m31-agent-panel.md) 的库级 Controller。没有另建 CRUD 注册表或模型驱动。

## 0.1 各书库的外部 Agent 连接（2026-11-21）

**现象。** 0.1 的外部 Agent 连接是跟着书库放的：哪个书库开着，就只认哪个书库自己的连接。0.1 的书库有三种：注册表出现以前就有的那个（`legacy`，它的根就是整个 0.1 文件夹），本机书库（`libraries/local`），账号书库（`libraries/account-<hex>`）。新版在正式身份下只接了 0.1 文件夹根上的 `mcp/`，也就是只接了第一种；作者要是在本机书库或账号书库里连的 Codex、Claude Code，换成新版以后连不上。

**0.1 写进外部 Agent 配置里的是什么**（0.1 的代码，`src-tauri/src/`）：

- 连接放在正在用的书库的根下：`mcp_server.rs:444-451`（`Server::start(root.join("mcp"))`，`root` 来自 `data_paths.rs:65-69` 的 `app_local_root`），`library_registry.rs:104-111`（`legacy` 的根是 0.1 文件夹本身，其他是 `libraries/<id>`），`library_registry.rs:113-128`（账号书库的 id 是 `account-` 加账号 SHA-256 的前 16 字节）。
- 配置里写的命令：`command` 是 0.1 可执行文件的绝对路径，`args` 是 `--mcp --connection <书库根>/mcp/connection-<id>.json`（`mcp_server.rs:413-420`）；服务名 `drifting_<这个 mcp 文件夹路径的 SHA-256 前 16 位>`（`mcp_server.rs:504-511`）。可执行文件路径交接后不变（[f7](../foundations/f7-platform.md#外部-agent-的命令行mcp)，正式身份和安装器保证；没有拿真的 0.1 安装包再核对一次）。
- 桥接进程读那个连接文件（`version: 1`、`socketPath`、`connectionId`、`token`，0600），连 `socketPath`，先发凭据再转发（`mcp_server.rs:964-1006`，参数规则 `:1758-1770`）。授权在同一个文件夹的 `grants.json`（version 1，只存令牌的 SHA-256；`:291-301`、`:582-588`）。
- `socketPath`：macOS 是 `mcp/bridge.sock`，路径超过 103 字节时改放用户缓存文件夹里的 `drifting-mcp/<文件夹路径 SHA-256 前 8 字节>.sock`（`:220-249`）。账号书库的路径总是超长，所以总在缓存文件夹；本机书库一般在旁边。Windows 是 `127.0.0.1:<端口>`，每次启动换一个端口，启动时把这个书库的连接文件改成新端口（`:306-348`）。

**新版原来接的**：`dr-view-agent/src/mcp.rs` 的 `init` 只用 `GrantPaths::for_app(dirs.data, …)`（改前第 438-447 行），也就是 `<0.1 文件夹>/mcp`（`dr-mcp/src/grants.rs:131-144`）；socket 规则和 0.1 一字不差（`private_files.rs:223-244`），桥接不管书库、照连接文件里写的去连（`bridge.rs:7-19`），参数规则照旧（`dr-platform/src/cli.rs:34-41`），启动修复只改它自己那个文件夹里的连接文件（`grants.rs:848-907`）。

**对照表**（外部 Agent 的配置一个字不改，0.1 原位换成新版以后）：

| 0.1 书库 | 连接文件 | 改之前 macOS | 改之前 Windows | 现在（两边一样） |
| --- | --- | --- | --- | --- |
| `legacy`（根是 0.1 文件夹） | `mcp/` | 接得上：新版把它当自己的文件夹，同一个 `bridge.sock`、同一份 `grants.json` | 接得上：新版启动时把连接文件里的端口改成自己的 | 接得上；2026-12-02 起按 `mcp/legacy-owners.json` 固定 0.1 已有授权 id 与 `legacy` 主人，旧授权只看得到原主人书库里的书，新版之后新建的授权照 M32 跨书库 |
| `local` | `libraries/local/mcp/` | 接不上：连接文件写的 socket（旁边的 `bridge.sock`，或缓存文件夹里的）没人在听，报「Drifting is not listening at this connection's socket」；就算连上，新版的 `grants.json` 里也没有这个授权（`{"ok":false}`） | 接不上：连接文件写的是 0.1 最后一次启动的端口，新版不改它、不认这个授权 | 接得上；只在新版的本机书库（没登录）开着时看得到书 |
| `account-<hex>` | `libraries/account-<hex>/mcp/` | 接不上：缓存文件夹里的 socket 没人在听；授权也不认 | 接不上：同上 | 接得上；只在这个账号的书库开着时看得到书 |

**做法：按原样接上，不搬不抄**（`dr-mcp/src/v1.rs`）。启动时读 0.1 的 `libraries.json`（导入用的同一套规则，`dr_import_v1::locate::discover`，只读），找出根以外、有 `grants.json` 的每个书库的 `mcp/` 文件夹，每个都照自己文件夹的规则单独接：自己的监听（macOS 就是 0.1 那个 socket 路径，Windows 是新端口，启动修复把新端口写进这个文件夹的连接文件），自己的授权、自己的服务器、自己的 `Host`。不搬授权、不复制文件的原因：搬到新版的文件夹里，授权就要能分清是哪个书库的、连接文件不在自己文件夹里，`GrantStore` 要大改；原样接上则 `GrantStore`、`Server`、`Host` 一行没改，0.1 万一被作者手动装回来，它的文件也还是它认得的样子。桥接那头什么都不用改：它本来就照连接文件去连。

**授权怎么不越过账号。** 每个 0.1 书库的连接只在新版打开的书库是它主人的时才看得到书：主人就是导入把这个 0.1 书库的书放去的地方（M10：账号的 0.1 书库进这个账号的书库，本机的或从没认领过的进本机书库）。新版打开的书库是谁的，看新版自己的 `libraries.json`（App 入口的 `mcp_v1_owner`，用导入的 `reimport::library_owner`；注册表没把它记成正在用的，就算谁的都不是）。别的书库开着时，这些连接照样连得上，但和没开书一样：只列基础目录，调用在开任何外部会话之前被拒（「no book is open」），服务说明里也不给出开着的书的 id（2026-12-29：换了账号登录、还没答留不留上一个账号的东西时，这台设备上所有外部 Agent 的连接都是这样，见 [m35「换账号时留下的东西」](m35-account.md)）；作者登录到那个账号，同一条连接报一次「书变了」以后就能用。一个书库的令牌只在自己文件夹的授权里，拿到别的书库的端点（或新版自己的端点）上会被拒。这和 0.1 一样：0.1 里别的书库开着时，这个书库的端点根本没人在听。

**写了 0.1 文件夹里的什么。** 只有 MCP 状态：根上的 `mcp/`，和 `libraries/<id>/mcp/`（socket 文件、Windows 上跟着新端口改写的连接文件）。别处一个字节不动（`data_folder_tests` 的 `serving_the_0_1_connections_changes_only_mcp_state`：macOS 规则下 0.1 文件夹前后完全一样，Windows 规则下只有两个连接文件变了）。作者家目录里的客户端配置，启动修复只在命令路径变了时改仍属于本安装的那一条，和新版自己的文件夹一样；这些文件没有锁，所以各书库的文件夹在新版自己的文件夹之后一个接一个地启动（一起启动时实测会互相顶掉，报「MCP configuration changed; try again」）。开发构建不受影响：它不看 0.1 的文件夹，除非 `DRIFTING_APP_DATA_DIR` 指着一个合成的（`dr_view_import::v1_data_dir`）。

**验收**（全是合成数据：0.1 的书库、授权、连接文件、客户端配置按 0.1 的代码写，`dr-mcp/tests/support/v1.rs`；书是 F8 种子）：

- `dr-mcp/tests/v1.rs`：一个合成的 0.1 文件夹，`legacy` 归账号 A、本机书库、账号 B 的书库，各连一个客户端（Codex 或 Claude Code）。客户端那头照 0.1 写的配置项取参数、过可执行文件的参数规则、走桥接，读开着的书（`entry.list`）。`macos_…`／`windows_each_0_1_library_kind_keeps_its_connection_for_its_owners_books`：A 的书库开着时只有 `legacy` 读得到，本机和 B 的看不到书；没登录时只有本机的；B 的书库开着时只有 B 的；说不清主人时谁都看不到。macOS 规则下核对了 `legacy` 和本机的 socket 在旁边、B 的在短文件夹，0.1 留下的旧 socket 文件被清掉重绑。`a_connection_waiting_in_another_library_follows_its_owner_in_and_out`：同一条连接跟着主人进出。`a_0_1_credential_is_refused_at_another_librarys_endpoint`：B 的令牌在本机书库和新版自己的端点上都被拒。负对照 `macos_…`／`windows_before_only_the_root_librarys_connection_reached_the_app`：只接新版自己的文件夹时，本机和账号书库的连接报「not listening」。
- `app/drifting/tests/mcp_v1.rs` 的 `a_client_configured_by_0_1_reads_its_owners_book_through_the_updated_executable`：MCP 客户端（rmcp 的子进程传输，和 Claude Code 一样起进程）照 0.1 写的配置项启动真正的 `drifting` 可执行文件，三种书库各读一次自己主人的书，再各被拒一次。
- `dr-view-agent/tests/mcp_lifecycle.rs` 的 `a_0_1_librarys_folder_sees_the_book_while_its_owner_library_is_open`：真的外壳里，主人的书库开着时这个文件夹看得到书、跟着换书；F6 换成别人的书库以后看不到，新版自己的文件夹照常。
- `app/drifting/src/data_folder_tests.rs`：上面那条「只写 MCP 状态」；`the_0_1_connections_follow_the_owner_of_the_open_library`（登录着是账号的、退出后本机书库是本机的、不是正在用的谁的都不是）；`only_paths_under_an_mcp_folder_count_as_mcp_state`。

**没验的**：Windows 上真跑（本机只能按 Windows 的规则在 macOS 上跑回环端口，外加交叉 clippy）；真的 Codex、Claude Code、Antigravity；真的 0.1 安装包里的可执行文件名（照 f7 的说法是 `Contents/MacOS/drifting`、`drifting.exe`）。

**待作者定**：

1. ~~**`legacy` 书库的连接看得到任何书库。**~~ **2026-12-02 已按作者决定补齐。** 首次启动时若存在 0.1 `legacy` 书库，`v1::load_or_pin_legacy` 一次性将根 `mcp/grants.json` 当时已有的授权 id 与 `legacy` 主人写入私有 0600 文件 `mcp/legacy-owners.json`（即使旧列表为空也落盘，避免捕获之后新建的新版授权；没有 0.1 `legacy` 书库则不写文件）。`inbound::serve_scoped` 按 `ScopedHost` 将这些固定 id 路由到受主人约束的独立 `Host`，`Connections::with_legacy` 随当前书库主人同步切换；新版之后在根 `mcp/` 新建的授权继续跨书库，在设置里对旧客户端重新连接会装上新的跨书库授权并撤销旧固定授权，不改 `grants.json` 格式。回归：`dr-mcp/tests/v1.rs`、`app/drifting/tests/mcp_v1.rs`、`app/drifting/src/data_folder_tests.rs`。
2. **设置里看不到、撤不掉 0.1 各书库自己的连接**（2026-11-23 已定发布后再补列表）。设置页只列新版自己文件夹里的授权；在新版里再连一次同一个客户端，会在它的配置里多出一条跨书库的新项，旧项留着。推荐：主人的书库开着时，把它的 0.1 连接也列进现有的列表、用现有的「撤销」（撤的是它自己文件夹里的那条），不加新文案。
3. **登录状态下把本机的 0.1 书库导进了账号书库**（导入允许）：那个 0.1 书库的连接仍只对新版的本机书库有效，看不到已经搬到账号书库里的书（不越权，只是看不到）。推荐：不改，在新版里重新连一次即可。

## 做了什么（大白话）

外部代理通过 `drifting --mcp --connection <文件>` 接入已经运行的应用。这个进程只在标准输入输出和本机连接之间转发协议，不开窗口，不获取应用单实例锁，也不启动日志或崩溃上报。macOS 使用私有 Unix socket，Windows 使用本机回环端口。连接使用当前打开的书；回到书架时没有可用书，切书后必须重新读取，不能把上一本书的观察带回来。

外部代理看到的工具目录跟着打开的书走。没开书时是注册表的基础目录；开着书时就是帮手为这本书用的那份目录：基础工具，加上这本书的模板声明、绑在开着「层级」开关的条目上的动作（例如小说模板书稿上的「新建章节」）。动作的工具名是稳定标识 `action:<书>/<条目>/<模板>/<动作>`，作者起的名字放在 MCP 的 `title`，描述里带所在路径和目标模板。切书、回书架或换库时，以及作者改了这本书的模板或层级、使列表变了时，应用发 `notifications/tools/list_changed`，客户端重新列。只是列目录不留任何记录，也不开外部会话。

设置里有 Codex、Claude Code、Antigravity 的连接、重新配置、配置和撤销，以及手动连接。没有只读／允许修改档位，读旧授权时丢弃这类字段。复制或写入客户端的配置只有应用路径及连接文件参数，令牌留在私有文件中。

帮手也能连接外部 MCP 服务。每本书保存自己的 stdio／HTTP 配置，秘密值放 F7 的钥匙串。`mcp_search` 查本机发现的目录；`mcp_call` 默认每次都走 M27 的 `ExternalPlugin` 确认，确认绑定当次配置与工具修订。2026-12-17 起作者可以按工具定档位、在确认时选「本会话允许」「本项目允许」，见「外部工具的档位与持续授权」。切书不把仍在原书运行的聊天转向新书的插件。

## 定下的事

**对外调用仍进入同一个 Runtime。** 网络层把目录中的名称包装成现有 `call_tool`，交给应用的 `AgentController::open_external`。外部 scope 和聊天共享工具执行器及读写调度器；没有绕过 M29 的读取覆盖、版本检查、来源回执及 `history.undo_agent`；和作者撞了只是这一次写不成，重新读再写就行，不会因为撞了两次断开连接。外部入口仅接受目录中的 Local 工具，不暴露提问、插件调用、模型设置或长任务控制。

**目录就是帮手的目录，MCP 不另存一份。** 没开书（或授权只限另一本书）时，`tools/list` 给 `Catalog::new()` 的基础目录。开着书时，`tools/list` 经 Host 的目录来源直接读 `AgentTools::catalog_for_book`：应用适配把帮手（`CompanionTools::shared`）用的同一个 `AgentTools`（克隆共享同一份缓存）交给 `McpGlobal`，在 Agent controller 的读租约下、MCP 反应器的阻塞线程上读，所以聊天和 MCP 的名字、说明、Schema 与 revision 天然一致，换库释放也会等这次读完。列目录不开外部 scope、不写审计或 journal、不排共享调度器；只有调用进入 Runtime。

**调用和列出的一致。** 调用先在打开的书的当前目录里找这个名字，找到才开 scope：基础工具照旧用 `name`，动作改用 `call_tool` 的 `action` 字段（M29 不许用 `name` 叫动作），都带当前目录的 revision。这条连接在本代次列过、而那一项的 revision 已经变了，就在进入 Runtime 前拒绝（「列出之后已经变了，请重新列」），不按客户端没见过的绑定执行。动作标识里的书不是打开的书，同样在进入前拒绝并说明它属于哪本书；本书没有绑定的动作和未注册的名字也拒绝。列目录不确认切书：切书后即使客户端已经重新列过，第一次调用仍报「书变了」，再调用才进入新 scope。

**目录变化的通知。** 服务器声明 `tools.listChanged`。每个选择代次（切书、回书架、换库或 Host 重挂）都发一次 `notifications/tools/list_changed`；连接初始化前订阅，初始化期间的变化也不漏。书内的变化也发：Host 记着本代次最后读出的目录，再读到不一样的（名字、顺序、revision、说明或动作名称有别）就把目录代数加一，每条连接各发一次。比较的时机有三个：应用适配用 `Host::follow` 订阅这本库的书目事件（`WsEvent::Book`），打开的书一有改动、且有客户端连着，就在 150 ms 内合并后读一次目录（`catalog_for_book` 按书目版本缓存，模板和层级没变时结构戳相同、直接复用原目录，比较只是指针相等）；列目录和调用时也各读一次；Runtime 拒绝一次动作调用后再读一次，以防查找和执行之间刚好变了，调用本身从不重试。改普通条目、正文、字段这些不改目录的编辑不发通知。

**外部审计不冒充聊天。** 每条连接／书代次有独立 session，工具 call id 由 Runtime 生成，外部 JSON-RPC id 不能控制写入来源。日志在 F2 的 `local_state`，scope 为 `agent.external.sessions`／`agent.external.events`，关联书 id；不建虚假 ConversationDoc、不加数据库迁移、不上传本机日志。accepted、started、回执和终态按序落盘；恢复核对真实 F3 回执并标记中断，不重跑工具。单项大结果只保存字节数和 SHA-256 摘要，完整回执按页保存，结束事件与最后一批回执同事务提交。损坏／缺号事件不能被当作成功恢复，已清除的书不能因追加日志复活。

**撤销、切书、取消与退出都是入口屏障。** 撤销先持久删除授权，再取消旧 lease；排队中的调用在取得共享调度器后再次核对授权和书代次。Host 发布新书前同步冻结旧 scope。scope 关闭等待实际工具线程和它持有的最后一个 ToolContext，已提交的修改保留并结算。连接初始化也有独立等待者：断线或 SDK 丢弃 handler 不会丢掉稍后才完成的 scope。取消读取后结束其 scope，避免重用客户端未收到的读取覆盖；结束的 scope 不会被同一连接悄悄重开。

**外部结果直接返回。** 使用 MCP `content` 的文本 JSON 和 `isError`，包含 session、book 与 M27 ToolResult；不同时放 `structuredContent`，避免旧 Claude Code 以其替代实际文本。当前上限为请求 1 MiB、响应 4 MiB、认证行 4 KiB。超长无换行输入立即断开，响应过大则结束 scope，要求分段重读；没有恢复旧的持久结果工件分页。连接数、排队调用数、请求 id 数及重复 id 都有界限。

**授权属于应用实例，不属于库。** 文件放 F7 `AppDirs.data/mcp`，开发 profile 的身份和目录保持隔离。例外是 0.1 其他书库自己的 `libraries/<id>/mcp/`（2026-11-21）：照原样接上，只对它主人的书库有效，见上面「0.1 各书库的外部 Agent 连接」。Unix 文件 0600、目录 0700，拒绝符号链接、不安全所有者或共享写权限；socket 超长时沿用用户私有缓存的短路径规则。Windows 端点只绑定回环，文件使用用户 AppData 的继承 ACL，不声称 Windows 支持 POSIX 权限。令牌以随机字节生成，registry 仅保存哈希；被撤销的旧 lease 即使重名连接再次建立也不复活。

**一键配置保留作者其他设置。** Codex 使用 TOML 编辑保留注释，JSON 客户端保留无关数字精度与内容；写入有备份、写前磁盘原值核对、原子替换及同步。外部客户端不参与本应用的文件锁，因此这不是跨进程原子 compare-and-replace；极短的最终核对／替换间隙仍可能撞上其他程序写入，原内容保留在备份。配置失败撤回新授权。启动修复只更新仍属于本安装的条目，不重建用户已经删掉的条目；不能从哈希猜回丢失的令牌。旧单书连接升级到跨书连接时先装好新的，再撤旧的；撞上非本应用条目则保留原授权。无法判定持久化是否成功时关闭授权缓存，重启重读，不继续以旧缓存授权。 同名的那条只认自己写的：参数和授权一字不差，才在启动时跟着新路径改。作者自己按「连接」「重新配置」时，只要那条还指着本应用 `mcp/` 文件夹里的连接文件，就当自己的写回正确的；撤销时还指着这份授权的连接文件就一并删掉。启动时遇到这种手改过的只提醒、不动它。没连成的原因按情形用界面语言说，并说该怎么办（`access.rs` 的 `trouble`）；原话只进日志。

**插件调用不自动重放。** stdio 的命令写名字（`npx`）或绝对路径，用受限继承环境及显式参数，进程组／Windows Job Object 负责收尾。HTTP 沿用旧版目的地址规则：回环可用 HTTP，公网必须 HTTPS，拒绝重定向、代理、私网解析及不安全地址转换；使用实际连接的 DNS 结果做检查。2026-11-24 App 别的客户端改成跟着系统代理走以后（[F7「第六轮」](../foundations/f7-platform.md#第六轮联网跟着系统代理走np2026-11-24)），MCP 往外连照旧不走任何代理，系统代理也不走：走了代理，地址由代理解析，这里就核对不到实际连到哪。本机端口直连有回归（`tests/outbound.rs` 的 `http_on_this_computer_never_takes_the_system_proxy`）。公网 MCP 要不要也跟着系统代理，是作者的事（`dr-mcp` 的 `outbound::destination`）。请求、响应、SSE 原始字节、头部和工具目录分页有界。过期会话和网络错误不会触发自动重新初始化并重发工具；只发一次调用，不自动处理新的输入轮或远程任务。中断后远端结果可能未知，不能宣称已经撤回远端修改。关闭连接时放弃还没回话的请求，不等它（SDK 自己会等到底）；告诉服务会话结束最多等五秒。管理器关闭时（退出、换书库）连到一半的 HTTP 服务器也要能收尾：握手不在中途丢下，已发的请求当场作废，由它自己结束；丢下的话，SDK 的连接任务会一直等下一条消息，退出就跟着等。

**命令照作者终端里的 PATH 找（2026-12-29，MCP-028）。** Mac 上从访达、程序坞打开的 App，PATH 只有系统那几个目录，找不到 `npx`、`uvx`，也找不到它们要用的 `node`。启动 stdio 服务器前起一次作者的登录 shell，读出它的 PATH，接在 App 自己的前面（`dr-mcp` 的 `outbound::path`）：最多等五秒，读不到就用自己的加上 Homebrew、`/usr/local/bin`、`~/.local/bin`、`~/.cargo/bin` 这几处；只读 PATH，只留在内存里，不写日志，不改 App 自己的环境。读到一次就一直用；命令找不到时再读一次，刚装的就找得到。作者给这台服务器自己写了 PATH 的照他写的。别的系统照 App 自己的 PATH（Windows 从开始菜单打开时已经是全的）。找不到时设置里说「找不到 npx」。

调用失败后先撤销连接的可用状态，再等待 transport 清理。清理失败同时保留原调用的“远端结果未知”和安全的清理错误，不会提前返回并留下 Ready 目录；即使持久状态写入失败，本机能力修订仍已失效。该边界按最新整合预审反馈补故障注入契约。

目录检查约束工具数量、分页、名称、Schema 结构／深度与本地引用；这不是完整 JSON Schema 元模式校验器。HTTP 端点在交给 SDK 前使用规范化 URI，接受合法的无尾斜线回环根地址。

**协议内容不进入应用日志。** rmcp 的服务层会在 debug／info 记录请求、结果或通知，异常初始化的 warn 也可能带全文。F7 的 stderr／文件格式层专门排除 `rmcp` 及其子 target，并且不能由 `DRIFTING_LOG` 的更细配置重新启用；其他日志和 `dr_mcp` 自己的固定错误状态保留。没有重写 SDK 协议，也没有全局关日志。合成捕获测试验证两种输出及显式 trace override。

**配置与确认按代次失效。** 每次配置保存、secret 引用变更、目录或连接变更都有新的能力修订，旧编辑表单和旧确认不能落到新配置。更新使用 F2 CAS，新 secret 引用只在对应配置成功提交后保留；失败仅清理本次创建的引用。书被清除后，同事务存在性检查拒绝保存配置或目录。切库时同步清空 PluginSlot，等待 Manager 的所有配置、钥匙串和连接收尾操作；旧 Manager 克隆不保留已释放库。

从程序坞退出、注销、关机时没有正常的会话结算，也走同一条关闭（`dr_shell::release::before_exit`），服务器起的子进程一起收掉（2026-12-29）。stdio 清理在排入异步回收任务之前立即终止进程组／Job；尚未执行的清理任务被 runtime 销毁时也有 Drop 兜底。正常关闭等待 reap 和 stderr 读取任务结束后才确认完成，已回收的组不会再次收到信号。紧急 runtime 销毁的回归只验证终止信号路径，不把它当作正常会话结算的证据；专门的主／孙进程回归区分这两个边界。

## 外部工具的档位与持续授权（2026-12-17）

2026-12-17 作者定（r1217 AG2）：照 0.1（`AgentMcpToolPolicy`、`agent_permission_grant`）补回。文案都是 0.1 原有的，九种语言照 0.1 的抄（`dr-i18n/keys.txt`）。

**档位**（`dr_mcp::outbound::ToolLevel`，每本书、每个服务、每个工具一个）：

| 档位 | 0.1 | Agent 调它时 |
| --- | --- | --- |
| 只读 · 自动（`AutoRead`） | `read`＋`automatic` | 不问，直接跑 |
| 只读 · 询问（`AskRead`） | `read`＋`ask` | 问；可以持续授权 |
| 写入 · 询问（`AskWrite`，新工具的默认） | `write`＋`ask` | 问；可以持续授权 |
| 禁用（`Disabled`） | `deny` | `mcp_search` 里不出现；照旧调了直接拒，不问，结果是 0.1 的原话 `This external tool is disabled by local policy.`，不碰服务 |

**说清楚内容会到谁手里**（2026-12-25，`aiConsent.externalAgents`、`aiConsent.toolArguments`）：「外部 Agent 访问」的说明最后加一句，它们读到的内容会发给各自的 AI 服务商；一个服务里只要有工具设成「只读 · 自动」，工具列表下面就写一句，设成这一档的工具不再先问，Agent 传给它的参数里可能带有作者写的内容。

**怎么接进运行时**：M27 在问作者之前先问工具执行器 `ToolExecutor::approval`（默认「问」）。只对 `ExternalPlugin` 的调用起作用：`PluginTools` 照档位和授权答「放行」「拒绝（带原因）」或「问」，放行的不记 `PermissionAsked`，拒绝的以 Denied 结算。付费生图照旧每次都问。作者在卡片上的回答照旧记进 journal（`PermissionAnswered`），持续授权本身不进 journal、不同步。

「只读」「写入」在新版只是作者给的标签，也写进授权：`mcp_call` 在运行时里照旧是一次写入（串行、绑配置和工具修订），没有因为标了只读就并行或跳过结算。

**确认卡**：`mcp_call` 问的时候，按钮从左到右是「拒绝」「本会话允许」「本项目允许」「仅这一次」（最后一个是主按钮，0.1 的顺序）。别的 `ExternalPlugin` 确认（付费生图）照旧只有「拒绝」「仅这一次」。点「本会话允许」「本项目允许」时先存授权、存成了再放行这一次；存不成（服务这时已经断了、档位刚被改）就不放行，卡片上显示原因，作者可以再点「仅这一次」或「拒绝」。

**一条授权**（`ToolGrant`）只认一次完全一样的调用：这个服务当时的配置修订、这个工具的定义（名字、说明、参数 Schema 的哈希，所以重连换了工具修订照样认，工具改了定义就不认）、这次的参数（规范化 JSON 的 SHA-256，存的是哈希不是参数原文）、给的时候的档位；范围是这个对话（本会话）或整本书（本项目）。Agent 下次发出完全一样的调用就不再问，同一个工具换了参数照样问。用到一次记一次最后使用时间。

**什么时候失效**：作者在设置里「撤销」；这个工具改了档位（这个工具的全部授权）；这个服务的配置再存一次（编辑、启用、停用，这个服务的全部授权；0.1 也是配置一变就失效）；这个服务被删。失效的授权照旧存着（带时间和原因），设置里只列还有效的。

**存在哪**：和服务配置一样只在这台设备上，`local_state` 的 `mcp.tools`，一个工具一行（键是书、服务和工具名的哈希），跟着书：书彻底清除时一起删。不同步：0.1 里这也是「这台设备上的安全决定」。改档位、加授权、撤销和配置的保存、删除排在同一把锁后面，设置里看到的总是最后存下的。

**设置**：每个工具一行，右边是档位下拉（`Select`，调试选择器 `mcp-level-<服务>-<工具>`）。服务列表下面一节「持续授权」：标题、0.1 的说明句（「这里只列出精确绑定到项目、服务器配置、工具 schema 与参数哈希的授权。」）、每条有效授权一行（工具名；下一行「本会话允许」或「本项目允许」· 档位），右边「撤销」（`mcp-revoke-<授权 id>`）；没有就是「没有持续授权。」。0.1 那行里的原始 `{scope} · {access} · {status}` 换成了已有的按钮和档位文案，没加新句子。

**测试**：`dr-mcp/tests/outbound.rs` 的 `a_tools_level_decides_whether_its_call_asks_and_disabled_is_hidden_and_refused`（四档各调一次，禁用的不出现在 `mcp_search`、调了是 Denied 和原话、服务没收到）和 `a_durable_grant_answers_the_same_exact_call_until_it_is_taken_back`（本会话允许只管这个对话和这组参数；本项目允许管全书；只存在这本书的 `mcp.tools`、不含参数原文；换一个 Manager 重连后照样认；撤销、改档位、配置再存、删服务各自让授权失效，原因对得上）；`dr-agent/tests/controls.rs` 的 `a_standing_answer_skips_the_question_for_plugins_only`（站着的回答只对 `ExternalPlugin` 起作用，付费生图照旧问）；GPUI：`dr-view-agent/tests/mcp_grants.rs`（真面板、合成 stdio 服务：确认卡有四个按钮，点「本项目允许」后调用跑了、授权存了，同样的调用第二次不问）、`mcp_settings::extensions` 的 `tool_levels_are_chosen_and_durable_grants_revoked_in_the_settings`（「持续授权」列出授权，点「撤销」后消失；档位下拉选「禁用」后存下）。

## 旧版 89 项与新版目录差异

旧版 `drifting-workspace-tool-contract.ts` 的 26 个读工具、62 个写工具，加 `read_tool_result`，组成对外 89 项；M29 的旧内置清单另外包含 8 个非对外工具，因此其总数是 97。新版对外直接导出 M29 的基础目录；完整名字由 [目录快照](../../../next/crates/dr-agent-tools/tests/snapshots/catalog__directory.snap) 验证，逐个旧作者工具的映射沿用 [M29 对照表](m29-tool-mapping.md)。开着书时再加这本书模板绑定的动作，数量随书而变，不进快照。数量变化不代表逐项等价或开放了 M29 排除的命令。

| 旧入口或范围 | 新版差异 |
| --- | --- |
| 概览、单对象读取、章节／要素／构想等 CRUD | 使用注册名称和 Schema；部分旧聚合读取拆为 book／实体列表／prose 查询。各旧名的具体对应见 M29 表。 |
| `revise_chapter`、`revise_element`、`revise_inspiration`、`revise_storyline`、`revise_material_note` | `prose.read`＋`prose.replace`；目前只支持已有段落的精确替换，保留 M29 的完整读取与版本要求。 |
| 六个 `replace_*_body` | 未开放整篇结构替换；不能借新建正文绕过 F3 缺失接口。 |
| `replace_storyline_chapters`、`update_relation` | 没有原子等价入口，继续等待 F3；不把多次调用称作一次事务。 |
| `delete_comment` | `comment.delete`，2026-12-17 作者定开放（M29 文首）。 |
| `delete_element_patch`、`delete_relation_type` | `patch.delete` 已不在注册表里；`relation_type.delete` 已随 RD 开放。 |
| `create_relation` | 必须省略 id，禁止重写未读的隐藏关系。 |
| `get_project_facts`／`update_project_facts` | 改为事实条目列表、put／remove；不是旧虚拟文件的整段覆盖。 |
| `write_plot_grid` | 拆成格子和行列命令；不提供旧整表替换的原子保证。 |
| `view_material` | 入站目录没有：外部 Agent 只拿得到素材和资产元数据（`asset.list`／`get`），不声称它看过图片或 PDF 内容。应用内 Agent 有 `view_asset`（2026-12-17 作者定），见 [M28「看图请求」](m28-model-providers.md#看图请求view_asset2026-12-17)。 |
| `read_tool_result` | 暂无旧结果工件分页；过大结果明确失败并要求更小读取。 |
| 来源撤回、回收站恢复、模板、布局及其他新版注册查询 | 直接来自 M29 的已开放目录，不为 MCP 再造别名或私有能力。 |

## 接口与外壳挂接

- `dr_mcp::bridge::run(path)`：`Launch::Mcp` 的无窗口入口；转发停止后关闭 runtime，不等待仍打开的客户端 stdin。
- `GrantStore`：应用身份级授权与串行文件操作。`connect/create_manual/revoke/repair_owned` 在返回 future 前已入队，丢弃等待者不丢弃文件收尾；`authenticate/validate` 只读短内存快照，`drain` 是队列屏障。
- `Host`：当前书与代次，`replace/select/suspend/open_external`；ScopeOpener 必须接 M31 同一个 Controller。
- `inbound::Server`：接受认证后的 rmcp 会话，`close` 同步取消入口、异步等连接和 scope 收尾。每条连接订阅 `Host::watch` 和 `Host::catalog_changes`，任一变化就发 `tools/list_changed`；列目录和调用都按 `Host::selection` 当下的书与代次。
- `Host::replace(book, Backend { opener, catalog })`：后端由应用适配一次给齐，`suspend` 一并收回；`Host::catalog(book, epoch)` 是列目录与调用共用的读取，`Host::follow(workspace)` 返回书目事件订阅，释放库之前丢掉。
- `outbound::Manager`：库级插件配置、目录及连接；`activate` 选择设置页显示的书，调用权限仍取 `ToolContext.book`。`PluginSlot` 在库边界替换，`PluginTools` 只新增 `mcp_search`、`mcp_call`。
- `dr_view_agent::mcp::init` 在 Agent 初始化前登记 release hook，并建一个共享的 `AgentTools` 放进 `McpGlobal`，`dr_view_agent::init` 用 `CompanionTools::shared` 交给帮手。它观察真实 Workspace 的书、书架与窗口激活，即使没打开帮手面板也工作；切到外部客户端不会清空最后激活窗口的书。切库后等新的 AgentHub 就绪，重建 Manager、Host 后端（开 scope 与读目录都经新的 controller）和书目订阅；`prepare_close` 先丢订阅再交出库。
- AgentHub 发布后显式调用 `attach_agent` 注册观察者，不能依赖 `cx.defer` 跨模块初始化：原生启动会在下一个实体创建时冲刷回调。回归把两个初始化拆开，覆盖真实窗口发现的这一时序差异。
- `mcp_settings` 通过 F6 `agent.mcpAccess`／`agent.extensions` 两个声明式设置入口呈现；按窗口缓存视图，关闭设置清空表单中的秘密输入。
- 扩展配置加载失败显示旧版错误文案，不冒充空列表。加载 ACK 与入站配置警告分开，按库代次、书和请求序号过滤；切到别书、返回原书或释放旧库后，迟到结果不能覆盖新状态。丢弃界面等待者不会丢弃 Manager 的后台操作与释放屏障。

## 验收

契约用 Rust 测试，正文只取 F8 种子；授权和客户端文件写临时目录，提供商与外部 MCP 服务只用本机合成服务。配置快照由测试生成。

- 入站集成测试经真实 Unix／回环连接列出 M29 目录、完整读章、修改段落并按来源撤回；还覆盖重复请求 id、长度限制、撤销、切书及切回、取消、断线、延迟创建 scope 和关闭时的实际写入结算。
- 书的目录（`tests/inbound.rs`，F8 小种子的两本书，动作从种子书的目录里找，不写死模板 id；夹具的目录来源读夹具 Runtime 自己的 `AgentTools`，并用 `Host::follow` 跟书目事件）：开着书时列出的名字、顺序、说明和 Schema 与 `catalog_for_book` 一致，动作带作者名称作 title、不含另一本书的动作；列目录前后 scope 为零，外部会话、审计事件与 workspace journal 的行数不变。书稿上的动作未读先拒（`read_required`）且不发通知，读后经同一 Runtime 新建条目并留下本 session 的回执。没开书时是基础目录，调动作报「没有打开的书」，不开 scope、不留审计。另一本书的动作、本书未绑定的动作和未注册的名字都在进入前拒绝：没有 scope、没有审计、没有回执。切书和回书架各收到一次 `list_changed`，重新列出的就是新书或基础目录；列过之后第一次调用仍报切书。改名一个普通条目不发通知；作者关掉动作住处的层级开关后，客户端什么都没调就收到一次 `list_changed`，按旧列表调用在进入前被拒、不重放；重新列出、重读后按新绑定在动作自己的层级下建成，前后只通知一次。
- 应用适配（`dr-view-agent/tests/mcp_lifecycle.rs`）：经适配层的目录来源读到的目录，与 `McpGlobal` 里帮手共享的 `AgentTools` 为同一本书算出的是同一个缓存实例（指针相等）；换库后重建的后端读新库的目录。
- 出站集成测试运行合成 stdio／HTTP 服务，覆盖发现、分页、秘密引用、每次批准与配置修订失效、取消、子进程退出、过期会话不重放、无尾斜线 URL、配置回滚及删除书后不复活；2026-12-17 起另覆盖工具档位和持续授权（见「外部工具的档位与持续授权」）。
- 清理故障注入经真实 Runtime 许可及 HTTP 调用，验证等待清理期间就失效旧目录，清理失败与状态 CAS 失败都保留原未知结果，错误原文不泄露，也不重发调用。
- 应用二进制回归验证：远端 EOF 后，即使客户端保留 stdin 打开，`--mcp` 进程仍退出；不打开 GUI、stdout 没有非协议文字。
- GPUI 回归覆盖不打开帮手栏时的书切换、F6 换库／端点保留、原生初始化时序，以及服务就绪后的真实点击和名称键盘输入。
- 真实窗口场景 `scenarios/mcp.json`：68 步，0 pending，正常退出；检查三客户端连接／重新配置／配置／撤销、手动连接、HTTP 表单和秘密值遮蔽、保存／停用／编辑／删除、stdio 切换和取消。已看截图。窗口使用关闭的回环端口验证连接失败后仍可管理配置；协议握手和实际插件执行由上述合成服务集成测试验证。

窗口复验（在 `next/`）：

```bash
cargo build -p drifting --example mcp-acceptance --features debug-bridge --locked
cargo drifting workspace scenario crates/dr-view-agent/scenarios/mcp.json \
  --app target/debug/examples/mcp-acceptance --out target/acceptance/m32-mcp
```

`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo xtask check`（含 audit）、`pnpm public:check` 和九语言同步检查通过。audit 无漏洞，12 条既有依赖通知；公开边界检查覆盖 5326 个文件。

完整 workspace 单线程检查为 1864 通过、0 失败、22 忽略。随后整合预审新增的两项清理失败契约均通过，并再次运行完整工作区：1865 通过、1 失败、22 忽略；唯一失败为未修改的书架封面测试限时。该测试组随后以同一产物串行重跑，10 项全部通过，10.90 秒。最终 1866 项均有通过记录；这不等同于最后一条两线程命令零退出码，整合复验建议用 `RUST_TEST_THREADS=1`。

Windows `x86_64-pc-windows-msvc` 的 `dr-mcp --all-targets` 已用 cargo-xwin、MSVC SDK 交叉检查通过，零警告。这是编译证据，不是 Windows 原生运行验收。

## 待协调

1. **K6／后续 v3 接回方：** M29 的结构正文、隐藏关联级联、转换及历史边界照其模块文档；不能因 MCP 已能列工具就解除排除。M17、M19 仍冻结，不启动旧分支复审；以后正式接回时再补实际 AgentTools 回归。
2. 真实 Codex／Claude Code／Antigravity 的安装路径、版本差异和作者自建服务由作者手测。本模块测试不读取或改写作者真实客户端配置，不使用真实提供商密钥。
3. **轨道 3（2026-11-19 已完成）：** 外部审计随库永久保留在用户本机、不自动裁剪，并在书彻底清除（`book.purge`）时由 `local_state_by_book` 同事务移除。`Runtime::recover_external` 与 `Journal::reconcile` 已改为 256 条有界分页扫描（跳过已关闭会话的事件解码，保留对未结束 `Open` 会话的 100% 连续序号与真实回执核对），并新增 `dr_agent::{external_sessions, external_events}` 及 `AgentController` 同名非破坏性分页查询（测试见 `dr-agent/src/runtime/external/tests.rs::external_audit_pagination_and_paged_recovery_preserve_all_rows_until_book_purge`）。
4. **轨道 4 的 M43／作者：** Windows 的原生启动、作业对象退出与安装目录手测；本模块提供回环测试及交叉编译证据。
5. **作者（2026-11-21 → 2026-12-02）：** 0.1 连接的三条待定里，第 1 条（`legacy` 授权按 `mcp/legacy-owners.json` 限原主人书库、新版新授权继续跨书库）已于 2026-12-02 按作者决定补齐；第 2 条（设置里列 0.1 连接，2026-11-23 已定发布后补）与第 3 条（维持现状）见「0.1 各书库的外部 Agent 连接」末尾。
6. **轨道 2 的 F5：** `Button::disabled` 当前禁用点击并变灰，但原生 AX 仍报告 enabled；GPUI 没有现成的 disabled builder。本模块窗口验收检查实际表单／列表变化与截图，未把 AX enabled 当成就绪证据；通用无障碍禁用状态由 F5 统一补，不阻挡 M32 接收。

## 代码位置

- `next/crates/dr-mcp/`：授权、客户端配置、私有文件、协议桥、入站 Host／Server（`inbound::serve` 接一个授权文件夹）、出站 Manager 和插件工具；`v1.rs` 是 0.1 其他书库自己的连接文件夹。
- `next/crates/dr-agent/src/runtime/external/` 及 `external.rs`：无模型循环的外部 scope、持久审计及恢复。
- `next/crates/dr-view-agent/src/mcp.rs`、`mcp_settings/`、`tools.rs`、`controller.rs`：应用生命周期、设置与同 Runtime 接线。
- `next/app/drifting/src/main.rs`、`examples/mcp-acceptance.rs`：正式命令入口和隔离的窗口验收入口。
- `next/crates/dr-platform/src/logging.rs`：M32 所需的 SDK 原文日志过滤；仅改两种输出的过滤挂接点。

## 轨道 3：出站清理 P2 复验（2026-11-09）

交回分支 `codex/m30-long-tasks-memory`，合入 main 后核对：队列描述的是预审冻结副本，修复及永久故障注入已经在本分支祖先 `0f3a1dc6` 中。本项不重复改写传输实现或扩大工具目录。

当前错误路径在等待 `close` 前设置 stale 与内存 `Status::Failed`，无论清理或状态落盘是否失败都使目录和旧确认修订失效。原始调用的“远端结果未知”保留；清理与状态落盘错误追加经过脱敏的说明，不覆盖原结果、不自动重放。作者按「停止」打断的那次调用同样不重放，但清理和状态都落稳以后后台重连这个服务一次，下一次调用照常能用（工具修订随连接换新，旧修订的调用没有发出去，模型被告知重新 `mcp_search`）；服务自己出错断开的停在「不可用」，等作者重连（Y-r2c-6）。设置里说的是作者语言的一句话（没启动起来、没有回应、连接断了、地址不能用……，`mcp_settings/extensions.rs` 的 `trouble`），认不出的才带上原文。

执行 `cargo test -p dr-mcp --locked` 全部通过，包括真实回环 HTTP／Runtime 的 `call_cleanup_failure_preserves_unknown_outcome_and_invalidates_catalog` 和 `call_cleanup_and_status_failure_still_invalidates_catalog`：清理阻塞期间即不可用，清理失败、状态保存也失败时仍不可用；原调用、初始化均只有一次；原始私密错误不外泄。测试是本机合成服务，不代表真实第三方 MCP 客户端或 Windows 实机验收。
