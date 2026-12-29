# M27：帮手运行时核心

2026-11-08。任务书是 `handoff/m27-agent-runtime.md`（已随过程文档清理删除，在 git 历史里）。本模块只做模型无关的本机运行时；模型接入、工具生成、面板分别由 M28、M29、M31 接上。

## 做了什么

- 新增无 GPUI 依赖的 `dr-agent`。模型驱动输出文字、思考、签名及回放数据、完整工具调用、用量；运行时把每个事件先记进本机日志，再供调用方读取。
- 普通对话、调用工具后继续、向作者提问、回答、中途插话、当前工具后停止、立即中止都走同一个状态机。测试驱动按脚本输出，可以停在指定位置等测试放行；不连真模型或官方服务。
- 写书仍走 F3 的命令，带 `Actor::Agent { session, turn, call }`。F2 把更新与结算记录放在同一事务，M27 读取真实结算记录附在工具结果上。失败的写入也可能有已提交部分，不能根据返回错误推断「什么都没写」。
- 新增每个对话一篇只追加的 Loro 文档。它是已持久化日志的对话投影；本机没有另一张消息表。中途崩溃后重放，不会重复消息，也不会重新执行工具。
- 新增 F2 迁移 `0007_agent_runtime`，存本机会话和有序事件；删除对话文档或彻底清除书时，相应日志一起删除。原来的结算记录事务与生命周期不变。

## 定下的事

1. **每个打开的库一个 Runtime，可以克隆。** `Runtime::new` 拒绝为同一个库建第二个运行时，避免恢复流程把仍在运行的会话当成崩溃，也让工具调度器始终共享。一个 run 对应一次作者请求；后续请求开启新 session，沿用 conversation id。每次插话应用时，当前 session 的 turn 增加。
2. **日志先落盘，投影随后写。** 本机事件和同步对话是两个恢复边界，不假装跨文档原子。稳定的 `session:seq` 是投影记录 id；投影失败或两步之间崩溃，`recover()` 重放补齐。书的更新和结算记录仍严格同一事务。
3. **只把对话内容放进同步文档。** 作者消息、助手完整或未完成的消息、工具结果；思考签名和 opaque replay 字段随助手消息保留。权限请求、控制指令、运行状态、本机结算行号不进入同步文档。工具输出自身应由 M29/M32 做隐私与内容筛选。
4. **不分权限档。** 本机读写和删除直接进入执行器。只有 `PaidImage` 和 `ExternalPlugin` 在执行前提问。一次许可绑定 session、turn、call、随机请求 id，以及日志中的完整参数；执行前重新核对冻结的工具描述和 revision。动态插件改变实现或 schema 必须改变 revision，执行器也必须执行该 revision 或拒绝。
5. **中止不等于撤销。** 模型流、未进入的调用、只读调用和作者等待可以取消；已进入的写入必须等到它的 future 结束并核对结算，再进入 `Aborted`。`RunHandle::join/finish` 返回后不得还有工具继续写。已写入的内容由 `history.undo_agent` 撤销。中止信号同时到驱动和邮箱，驱动可能先看到、先把流关掉：流带着错误结束时，只要中止已经发出，就先把邮箱读完，记成 `Aborted`，不记成失败（2026-12-25；`controls.rs` 的 `an_abort_the_driver_sees_first_still_stops_the_run`）。
6. **停止与插话都有明确边界。** 插话先持久化、按接收顺序在下一次模型调用前应用；不会打断正在提交的工具。停止会完成当前已开始的调用组，取消批次里其余未开始的工具；流式输出期间没有工具在执行时直接停止。控制调用同步只做非阻塞投递，返回的 future 等待持久确认；自然结束先关闭邮箱作为裁定点，尚未持久确认的竞态请求明确得到 `Closed`，不与终态存储共用锁。外部插件的调用不算「正在提交」：它在 App 外面，可能几分钟不回话，停止和中止都立刻取消它，不等。
7. **有界并发，写入有屏障。** 相邻、无需许可的读工具组成一组，默认最多四个并行。写工具单独运行，不能穿过前一组读；后续读也不能穿过写。同一 Runtime 的不同 runs 共享组锁，组间保守串行。M29 仍负责 F3 操作级并发、作用域和修订 CAS；这里没有复制整套工具清单。外部插件的调用不进这把锁：一个不回话的插件不挡住别的对话。
8. **不默认限制模型轮数。** `max_model_rounds` 默认 `None`，只有作者明确提供限制才停止；没有隐藏的输出 token 上限。[M28](m28-model-providers.md) 已将模型、能力和迭代上限移到每次 `Start` 接收的不可变 `RunConfig`，同一个驱动按该快照分派提供商。

## 事件和状态机

日志格式版本 `PROTOCOL_VERSION = 1`。`JournalEvent` 是 `{session, seq, turn, event}`；SQLite 中 `seq` 从 1 连续增加，每次追加校验上一条序号，旧序号写入会失败。

完整重放先验证首条 `Started` 的版本和连续序号，再创建或修复对话。增量读取每次点查首条版本，只解码游标后的事件，已经接收的前缀保持不可变。

| 事件组 | 事件 |
| --- | --- |
| 生命周期 | `Started`、`StateChanged`、`Failed`、`Recovered` |
| 对话 | `UserMessage`、`TextDelta`、`ThinkingDelta`、`ThinkingSignature`、`Usage`、`AssistantMessage` |
| 工具 | `ToolProposed`、`ToolStarted`、`ToolFinished` |
| 作者回答 | `QuestionAsked`、`Answered` |
| 两种许可 | `PermissionAsked`、`PermissionAnswered` |
| 控制 | `SteeringReceived`、`SteeringApplied`、`StopRequested`、`AbortRequested` |

`ToolProposed` 表示模型提出，`ToolStarted` 表示执行器即将进入；都不等于书已经改了。`ToolFinished.settlements` 才引用 F2 已持久化的实际写入。没有变更的写命令可能没有结算记录。

| 状态 | 下一步 |
| --- | --- |
| `Streaming` | 流式输出；结束后进入工具或完成；控制可以令其停止 |
| `RunningTools` | 完成本组，进入下一组、回答等待或下一次模型调用 |
| `AwaitingAnswer` | 正确 request 的回答成为当前工具结果，不重新执行该工具 |
| `AwaitingPermission` | 正确 request 的允许才进入工具；拒绝作为工具结果交给模型 |
| `Stopping` | 禁止启动下一调用；已进入的写入结算完毕后终止 |
| `Completed / Stopped / Aborted / Failed / Interrupted` | 终态；旧控制请求不能复活运行 |

回答错 session、turn、call 或 nonce 会得到 `StaleRequest`，不会消耗真实问题。所有控制确认在日志持久化之后发出；仅成功投递不代表已接受，调用方仍须等返回的 future。驱动必须以 `Finish(Complete|Tools)` 明确结束，连接突然结束是失败，不能算成功。流式文字与思考按 block index 合并；同一个 index 改变类型会报协议错误。

驱动把断掉的响应从头再要一次时发 `DriverEvent::Restart`（2026-12-23，见 [M28](m28-model-providers.md)）：这一轮收到的文字和思考作废，运行时再写一条 `StateChanged { Streaming }`。日志没有新的事件种类，恢复、面板等读者本来就在这条事件上重新开始这一轮的消息。交出工具调用以后再来 `Restart` 是协议错误。

## 流式文字分批落盘（2026-11-13）

原来模型每吐一个 token，`TextDelta` / `ThinkingDelta` 就单独一个 SQLite 写事务。现在 `Journal` 把同一内容块（同一轮、同一 index、同是文字或同是思考）连续到来的增量拼成一条，仍写成同样的 `TextDelta` / `ThinkingDelta` 事件。日志格式没变，已有的日志照读；恢复、面板、长任务等所有读者折叠出来的文字，和逐条写时一模一样。什么时候写：

- 换了内容块（另一个 index、文字换思考、换轮）时，先把上一块写掉；
- 攒着的第一段已经等了 `Options::stream_flush`（默认 100 ms）就写。流停住、一时没有新字时，由每个 run 一条小定时线程按时叫醒去写；这条线程不持有库，随 run 结束。攒到 16 KiB 也立刻写；
- 其他任何事件（思考签名、工具提议、用量、搜索活动、插话、停止、中止、状态变化、`AssistantMessage`）落盘前，先把攒着的文字写在它前面，和它同一个事务；
- 所以一轮结束、停止、中止、驱动报错都会带上攒着的文字。运行在流中途出错（同一 index 换类型、驱动 panic）时，失败路径先写攒着的文字，再从日志补未完成的消息；连这次都写不进去，就丢掉它。
- 磁盘满了，失败本身也写不进日志时，这一轮照样算结束（`Runtime::unsettled` 记着是哪个 session、为什么）：面板显示失败，不再一直「思考中」；有地方写了，下一次读这段对话或接着说话时补上结尾（`settle_failed`），不用重开 App。

崩溃时的保证（实现与说明在 `journal.rs` 的 `Journal`）：

- 落盘的日志永远等于「每个增量各写一条」的日志、把同一块的连续增量拼起来：不乱序，不撕裂（每次写是一个事务）；
- 已完成的消息、工具结果和任何控制事件落盘时，在它之前流出的文字一定已经在日志里；
- 崩溃最多丢正在流的那条消息末尾、还没写的一段：不超过 `stream_flush` 的时长或 16 KiB。写失败时缓冲留着，下一次写把它带上，日志中间不会留洞。恢复照旧从最后一段增量重建 `complete: false` 的消息。

`stream_flush` 为零时每个增量到了就单独写，和原来一样。

面板只读日志（`dr-view-agent` 的 `read_snapshot`，按存储通知刷新），所以现在看到的是每 100 ms 左右一段新字，不再每个 token 一刷；原来每个 token 都触发一次通知和一次整本书会话的重读，这部分开销也随之降下来。要恢复逐 token 显示，M31 得另外读 `Runtime` 里尚未落盘的缓冲并在每个增量时被叫醒；这次没有改 `dr-view-agent`。

## 对话追加与开库恢复（2026-11-13）

- **追加不再整篇解析。** `dr_doc::conversation::EntryIndex` 记住每个事件 id 在列表里第一次出现的位置（读不懂的记录不算，和 `entries()` 的读法一样）。追加新事件不解析已有记录；重放一条已投影的事件只解析被比对的那一条。索引不存储，只认它见过的那篇文档：列表只增不减，长度和最后一条都没变就是同一个列表，否则（导入了别的设备的记录、别的会话写过）整篇重建一次。`ConversationDoc` 自带一个，`Journal` 带着它往返持有者线程。一个会话 M 个事件的重放从约 M²/2 次解析降到 2M 次。对话的存储结构和合并行为不变。
- **开库恢复跳过已结清的会话。** `recover()` 把一个会话完整重放过（投影补齐、未完成的消息和调用已关上、已是终态）之后，在 `local_state` 的 `agent.settled` 记下 `<格式>:<协议版本>:<最后序号>`，随书清除。下次开库，日志仍然停在这个序号的会话直接跳过：日志只追加、对话只增、终态会话不会再有新事件，再重放一遍也什么都不会写。日志变长了、标记的格式或协议版本不同、没有标记（以前的日志）时，照旧完整重放；`recover()` 也不再把同一个会话的日志读两遍。以后改 `project` 或 `reconcile`，让旧日志重放会多写东西时，要改 `SETTLED_FORMAT`，所有会话再重放一次。
  - 和原来的差别只在报错上：已结清的会话不再每次开库都重新校验。若别的设备伪造了本机会话 id、内容不同的记录（只有程序错误才会），原来的重放会在这里报错，现在不再碰它；所有会话都已结清时，`recover()` 也不再打开文档，在只读库上不再因此报错。
  - 用新版第一次开库时，所有旧会话各重放一次；之后只重放上次开库以来结束的会话。

## 请求有多长（2026-11-16）

大白话：每次请求模型之前，`context::prepare` 先估一下这次要发的东西有多少 token，看装不装得下模型的上下文。原来按「一个字节算一个」估，中文一个字三个字节，就算成三个，比实际多出两三倍；上下文小的本地模型（Ollama 报给 qwen3:14b 的 40960）连示例书的第一句都被判成太长，一个请求都没发出去（M28 末尾记的实测）。现在按字的种类估，接近实际、仍偏保守。

- **怎么用这个数**：上下文（模型报的，问不到时 32768）减掉输出余量、再减一成，剩下的给这次请求。输出余量是作者给的或模型的输出上限；都没有时是上下文的八分之一、最多 8192（`context::output_reserve`，同日监管会话定：原来不管窗口多大都留 8192，小窗口吃亏；40960 留 5120，32768 兜底留 4096），无论哪种都至少 4096。固定的部分（系统指令、工具清单、钉在最前的 `BOOK_STRUCTURE.json` 等）装不下就停下（面板上的「继续此任务」）；对话装不下就从最早的整组消息开始省略，调用和它的结果不拆开。签到用同一个上下文和余量。
- **停下时说原因**（2026-12-26）：因为装不下而停的，面板那张卡说清楚，不再只有「继续此任务」：要发给模型的内容超过了它的上下文，一个字都没发出去。自己连的服务还写出现在按多少算（`context::context_window`；没填、也问不到时就是 32768）和去哪一格改；卡上多一个「前往设置」，直接到模型那一节。改大以后点「继续此任务」，用的是新的数，真的接着做。以前它什么都不说，继续几次都停在原地。原因是 `Event::Checkpoint` 里的 `context::CONTEXT_CAPACITY`，面板读成 `RunSnapshot::over_context`。测试：`dr-view-agent/tests/panel.rs` 的 `a_context_too_small_says_so_and_goes_on_once_it_is_set`。
- **怎么估**（`context::estimate_tokens(&impl Serialize)`、`context::estimate_text_tokens(&str)`）：四家在线服务和本地模型用同一套。各家分词器不一样，每种字都按已知分词器里最费的那种的大致比率算：

  | 什么 | 怎么算 | 大约几个字节一个 |
  | --- | --- | --- |
  | 中文和别的非 ASCII 字 | 一字 1.5 个，每一段连着的字向上取整；基本平面以外的（表情、生僻字）一字两个 | 中文 2 |
  | 英文 | 一个词每四个字母一个，不足四个也算一个 | 3.5 |
  | 数字 | 一位一个（有几种本地模型把数字拆成一位一位的） | 1 |
  | 标点 | 连着的每两个一个 | 1.5～2 |
  | 空白 | 单个空格、制表符跟着后面的词，不另算；别的一段算一个 | |
  | JSON | 照模型读到的样子：字符串按内容算、引号再加一个，键也一样、冒号逗号再加一个，括号和分隔符各一个；装着 JSON 的字符串当普通文字算，转义不重复计（钉在最前的那条记录里，`BOOK_STRUCTURE.json` 从 2026-11-24 起不再是字符串，原样作为 JSON 放进去，见下面「小上下文下的余量」） | 工具 Schema 2～3，书的结构（带中文名字）约 2 |
  | 对话记录自己的 `id`、`session` | 不发给模型，一字节算一个（2026-11-24 起，见下面） | 1 |

  中文按 1.5 个算（同日监管会话定）：Anthropic 的分词器上常见的中文字常常一字一个多，生僻字更多，Llama 3 系的本地模型也差不多；估少了，书大、对话长、快填满窗口时，在线服务会直接拒掉这次请求（`dr-agent-providers` 现在没有「超出上下文」这类错误，也不会省略后重发），Ollama 不报错、悄悄截掉多出来的。

- **只会比原来宽，不会更紧**：任何东西估出来都不超过它的 JSON 字节数（原来的估法），原来装得下的现在一定装得下；1M 上下文的服务只会少省略、不会多省略，超过窗口的照样省略到装得下。
- **实测**（dr-testkit 的样书）：《慢钟》《阿Q正传》正文约 2 字节一个、《傲慢与偏见》约 3.5 字节一个、工具 Schema 2～3 字节一个。showcase 种子里《慢钟》的书的结构 35 KB，原来算 35 000 个，现在约 18 700 个（照 Qwen 一类分词器粗算约 13 000 个）。
- **示例书第一句**（showcase 种子的《慢钟》，发「你好，本地模型」）：钉在最前的部分（书的结构、项目记忆、请求本身）原来算 40 380 个，现在约 21 250 个；系统指令和工具清单合起来约 2 000 个。上下文 40960 扣掉 5120 输出余量和一成以后能给约 29 700 个，富余约 8 500；问不到上下文时的 32768 兜底扣掉 4096 和一成以后能给约 23 400 个，富余约 2 100，也发得出去。（2026-11-24 CX 重量：那天准确的数是 1 771；11-19 加了四个工具以后只剩零到十几个，现在是 2 168，见下面「小上下文下的余量」。）
- **签到**（`proactive::checkin`）判断书的说明放不放得下，原来也按字节、也固定留 8192，现在用同一套估法和余量。
- **测试**：`dr-agent-tools/tests/context_estimate.rs`（中文一字至少 1.5 个、约 2 字节一个；英文一词至少一个、约 3.5 字节一个；工具 Schema 按 JSON 算、约 2～3 字节一个，书的结构约 2 字节一个，装着 JSON 的字符串不重复计转义；什么都不超过字节数；1M 上下文：原来要省略的整段对话现在整段发，超过窗口的照样省略、估数不超过余量）、`dr-view-agent/tests/local_context.rs`（App 的控制器、系统指令和工具，真的模型驱动走本地路线、对着本机假服务：上下文 40960 和 32768 两档，showcase 种子里《慢钟》的第一句都发出去了，假服务各收到一个请求，这一轮正常结束；上下文 16384 时装不下书的固定部分，照样一个请求都不发、停在「继续此任务」）。`dr-view-agent/tests/v3_guidance.rs` 的 `oversized_guidance_never_sends_a_truncated_suggestion_request` 原来的「超长说明」是按字节定的大小（75 万字节英文），按 token 估约 21 万，在共用的 25.6 万窗口里放得下了；断言不变，这一个测试的窗口换成 12.8 万，让说明按 token 也确实超长。

### 小上下文下的余量（CX，2026-11-24）

大白话：报 32768 的本地模型（或问不到上下文、落到 32768 兜底的）发示例书第一句，大约十次里有一次在发出前就停在「继续此任务」。原因是余量只剩零到十几个 token，过不过要看这次会话随机生成的 id 里数字多不多（数字一位算一个，字母四个算一个）。余量是 11-19 给 Agent 加任务计划和工作记忆四个工具时吃掉的。现在书的结构说明原样作为 JSON 放进钉住的那条记录，不再是「装着 JSON 的字符串」，模型少读一层反斜杠，估数少约 2 200 个；每条对话记录自己的 `id`、`session`（不发给模型）一字节算一个，同一个请求每次估得一样。作者看到的不同：32768 时示例书第一句每次都发得出去，还剩约 2 200 个；模型读到的书的结构说明内容一字不差，只是少了转义。

**21 340 是什么**（showcase 种子的《慢钟》，发「你好，本地模型」，改之前；括号里是 Qwen3 分词器的真实数，用本机缓存的 Qwen3 `tokenizer.json` 和它的对话模板离线数的，只作对照）：

| 部分 | 估数 | 字节 | 说明 |
| --- | --- | --- | --- |
| 钉住的那条记录 | 21 334～21 342 | | 下面四样之和 |
| · `BOOK_STRUCTURE.json` 本身 | 18 683（12 766） | 35 530 | `levels` 10 826（15 个层级，每个带一串 id、各项设置的来源、动作和它 64 位的修订号）、`templates` 5 505（12 个模板）、`project_agent` 954、`project_tabs` 545、`roots` 326、别的十项合计约 530 |
| · 作为字符串放进去多出的转义 | 2 179（610） | 3 920 | 每个引号前一个反斜杠：`\":\"` 这类标点串按「两个一个」算得多 |
| · 请求状态和来源说明 | 约 270 | | 两段来源说明 81、原话 11、任务、`other_steps` 等 |
| · `PROJECT_MEMORY.md` | 94 | 190 | |
| · 记录自己的 `id`、`session`、`turn`、`kind` 和键 | 107～115 | | 随机 id 里数字多少决定 |
| 作者的这一句（一条记录） | 约 111（4） | 162 | 字本身 11，其余是记录自己的 id、键 |
| 系统指令 | 1 155（725） | 3 821 | |
| 7 个工具 | 2 218（1 605） | 5 921 | `update_task_plan` 一个 1 013 |
| 固定加的 | 568 | | 512 加每个工具 8 |

整个请求估约 25 390，Qwen3 真实约 16 010（连对话模板）。

**余量是哪里没的**（32768 兜底，估数）：

| 时间 | 提交 | 余量 | 变化 |
| --- | --- | --- | --- |
| 11-16 | `000545c13`（加这条测试时） | 1 771 | 那时文档写的「约 2 100」是粗算 |
| 11-17 起 | 主要是 `444fb132c`、`dfdfa14c4`（关系重做） | ＋21 | 结构说明加了 `relations` 一句（86），写书模板的 Agent 说明加了一句关系（71），人物模板去掉了关联模块（−177），两个修订号的数字多了 8；合计结构说明少 8 个，它的转义少 13 个 |
| 11-19 | `9aeda52c0`（M30 接上任务计划和工作记忆的四个工具） | −1 708 | 四个工具 1 520 加数组 4、每个工具固定加 8 共 32，系统指令加一段 152 |
| 11-20 | `16df28e0f`（编辑步骤要写到目标的内容） | −81 | `update_task_plan` 的说明长了 77，系统指令那段长了 4 |
| 11-24 | 合并前的 `main` | 0～15 | 随机 id 决定，所以大约十次红一次 |

CM4a、CM1 和这一轮别的几路没有让它变大。

**改了什么**（`context.rs`）：

- **书的结构说明原样作为 JSON 放进钉住的记录**（`pins`）：一段本地上下文的文字本身是一个 JSON 对象（`BOOK_STRUCTURE.json`）时，用 `RawValue` 一字节不差地放进去，不再转成字符串；别的（`PROJECT_MEMORY.md`、`WORKING_MEMORY.md`，哪怕以 `{` 开头）照旧是字符串。模型读到的内容一样，少了每个引号前的反斜杠。估数照模型读到的样子算，所以跟着少：这本书的结构从 20 862 到 18 683。没有改任何一种字的算法，四家和本地都一样，也没有省掉任何内容。签到（`proactive::checkin`）那条请求里书的说明照旧是字符串，这次没动。
  2026-12-23 起它是 `pins` 前面单独的一条记录（`context::Pins::leading`），放法不变，见 [k6-agent-tools.md](k6-agent-tools.md)。
- **对话记录自己的 `id`、`session` 一字节算一个**（`record_cost`）：它们是 App 自己的账，任何一家的请求里都没有（各家只发角色、内容、调用和结果）；原来按文字规则算，随机 UUID 的数字多就算得多，同一句话每次估得不一样。一字节一个是任何分词器的上限，按文字规则算从不超过字节数，所以每条记录只会比原来算得多（这次的两条记录各多 2 到 16 个），不会更少。
- **为什么不会估少**：两处都没有降低任何一种字的费率；第一处少算的是模型确实不再读到的反斜杠，第二处只加不减。输出余量（32768 留 4096）和一成余量照旧，没有动。它们不算重复留：输出余量是给回答的，一成是给估算误差和各家对话模板的。这次对照 Qwen3：整个请求估 23 228，真实 15 398，估数是真实的 1.5 倍；32768 时 Qwen3 真实还剩约 17 000 个给回答。中文按一字 1.5 个算是照 Anthropic、Llama 3 这类更费的分词器定的，在 Qwen3 上显得多，这次没改。

**现在的余量**（估数，每次一样）：32768 兜底剩 2 168；40960 剩 8 516；16384 照旧装不下书的固定部分、一个请求都不发。四家云端：钉住的记录里有书的结构说明时都少算这一层转义（书的结构说明少算约一成），对话长到要省略时能多留一些更早的消息；每条记录多算几个到十几个，上千条的对话多几千个、省略得稍早一点。没有书的结构说明的请求（单元测试里的 1M 上下文那条）只有第二处，`a_million_token_context_keeps_at_least_what_it_kept_and_still_cuts_to_fit` 照旧通过。

**测试**：`dr-view-agent/tests/local_context.rs` 的 `a_small_local_context_sends_the_sample_books_first_message`：40960、32768 两档照旧发出一个请求、正常结束；读回这次请求存下的估数（`agent.context` 的 `Checkpoint`），两次 32768 的估数完全一样，余量至少 `HEADROOM_AT_32K` = 1 024（现在 2 168，书的固定上下文再涨 1 100 多就每次都红）；16384 照旧一个请求都不发、不存估数。`dr-agent-tools/tests/context_estimate.rs` 加两条：`the_book_structure_is_pinned_as_json_not_as_an_escaped_string`（钉住的记录里结构说明一字节不差、读回是同一个 JSON 对象、没有转义的那一份；以 `{` 开头但不是 JSON 的项目记忆照旧是字符串；记录的估数不超过结构说明自己的估数加上换成空对象时整条记录的估数再加 2；转义的那一份至少多算 5 %）、`random_record_ids_count_the_same_whatever_their_digits`（全是数字和大多是字母的两种随机 id 估数一样，不少于原来的算法、不超过字节数）。

## 图片（CM4a，2026-11-24）

大白话：作者发给 Agent 的一条消息可以带图片（拖进、粘进 Agent 栏的输入框，界面见 [M31](m31-agent-panel.md)「图片（CM4a）」）。图片的字节只存在这台设备上，同步的对话里只记「这条消息带了哪几张图」；看得了图的模型收到字节，看不了的模型不问它，Agent 在对话里照实说一句。依据是 [custom-modules.md](../custom-modules.md) 第 16 节第 1 条（「丢草图」那条路要先能收图片），任务书 `handoff/resume-1123.md` 的 CM4a。

- **收什么**（`dr_agent::images`）：PNG、JPEG、WebP，按字节本身认格式（文件头），不看文件名。三家协议和 Ollama 的 OpenAI 兼容接口都收这三种；GIF 不收（Ollama 不认，OpenAI 只收不动的）。一张最多 `MAX_IMAGE_BYTES` = 7 MiB（base64 以后 9 786 712 字节，在 Anthropic「API 上一张 10 MB（base64 后）」以内）、边长最多 `MAX_IMAGE_SIDE` = 8000 像素（Anthropic 的 8000 × 8000）；一条消息最多 `MAX_IMAGES_PER_MESSAGE` = 4 张。`images::inspect(字节)` 给出 `ImageRef { sha256, mime, width, height, size }` 或 `ImageError::{Unsupported, TooLarge, TooMany}`，界面在加进输入框时就用它说超了什么。
- **字节存在哪**：没有附件的先例可照（对话里从没有过附件；素材库的字节存储会跟着同步上传、算进 Hosted 配额，而且放进去的文件会出现在素材库里），所以照任务书最保守的做法：**只存在本机**，书库根目录旁的 `agent-images/<对话 id>/<sha256>.<扩展名>`，先写临时文件、`fsync`、改名；同一对话里同样的字节只一个文件。`images::read` 读回时核对大小和 SHA-256，对不上当没有。路径只由校验过的 `ImageRef`（64 位小写十六进制摘要、三种格式之一、尺寸在上限内）拼出来，别的设备同步来的记录不会变成任意路径。
- **对话里记什么**：日志的 `Event::UserMessage` 多一个 `images: Vec<ImageRef>`（空时不写，旧日志照读）；投影到同步对话的作者记录 `payload` 是 `{"text": …, "images": [ImageRef…]}`，没有图片的消息仍然只有 `{"text"}`，和以前逐字节相同（`images::user_payload`；面板 `state.rs` 的投影用同一个函数）。字节从不进同步文档、日志或书文件。别的设备收到这段对话：有图片的记录、没有字节，界面画一个空的占位，发给模型时是一行字。读记录用 `images::payload_images`，读不懂的一项占着位置是 `None`。
- **一次请求带哪些**：模型看得了图（`RunConfig::sees_images()`：冻结的 `ModelCapabilities.image_input == Some(true)`，DeepSeek 的路线一律不算，OpenAI API Key 的路线一律算，见 [M28](m28-model-providers.md#图片cm4a2026-11-24)）时，`Worker::request_images` 从对话最新的作者消息往前，取本机有字节的图片，最多 `MAX_IMAGES_PER_REQUEST` = 20 张（Anthropic 一次请求超过 20 张就对每张用更严的尺寸）、合计 `MAX_REQUEST_IMAGE_BYTES` = 32 MiB（base64 约 43 MiB，远在 Anthropic 一次请求 128 MB 以内），刚发的那条的四张一定放得下。字节放在 `DriverRequest.images`（`RequestImages`，按「哪条记录、第几张」取），同一 run 里按摘要缓存，不每轮重读。没带上的图片、看不了图的模型收到的每张图片，由 M28 的各家写法变成一行给模型的字。
- **看不了图的模型**：作者这条消息带图、这次运行的模型看不了图时，运行时**不问模型**：作者的消息照常记下（带着图片），Agent 的回答就是调用方给的那一句（`ImageAttachments::unseen_reply`，界面按作者的语言给「现在用的模型看不了图片。请换一个能看图的模型再发。」），走和模型回答完全一样的事件（`StateChanged Streaming`、`TextDelta`、`AssistantMessage`、`Completed`），所以面板、同步、恢复都不用另认一种东西。选它而不是让模型自己说，是因为它确定：不花一次请求，也不依赖本机小模型肯不肯照实说（任务书「按最简单、最不会出错的做」）。之后作者换成看得了图的模型接着说，历史里的图片照样带上。
- **请求有多长**：`context::image_tokens` 按每 28 × 28 像素一个 token（Anthropic 的 visual token、OpenAI 的 patch）估每张图，一张最多算 10 000（OpenAI 较新的模型默认细节下一张最多读 10 000 个 patch；Anthropic 一张最多 4 784），只算一次请求会带的最新 20 张，加进「请求有多长」的估算；模型看不了图时不加（那时每张是一行字，随消息一起算）。
- **清理**：`Runtime::recover()`（每次打开书库）先 `images::sweep`：`agent-images/` 下对话 id 在这台设备上已被彻底清除（单独清除，或随书清除）的文件夹删掉。还在的对话、这台设备没存过的对话名下的文件夹都不动。尽力而为，删不掉下次再删。
- **没带走的**：书库备份、`.driftingbook`/`.driftingproject` 书文件、同步都不带这些字节（见「等作者的事」），在另一台设备或恢复备份后，这些图片是占位。

接口（只加不改）：`Runtime::start_with_images(Start, ImageAttachments)`（`start` 等于不带图片的它）；`ImageAttachments { images: Vec<Arc<[u8]>>, unseen_reply: String }`；`dr_agent::images::{inspect, read, user_payload, payload_images, ImageRef, ImageError, RequestImages}` 和上面的几个上限；`RunConfig::sees_images`；`ModelCapabilities.image_input: Option<bool>`（M28 从各家清单填）；`DriverRequest.images`。只有作者的新消息能带图片：插话、回答提问、接着做、恢复都不带，带了在开始前拒绝；超过张数、格式不对、看不了图却没给那一句，都在写任何东西之前拒绝（`Error::Protocol`）。

测试（全部用 `dr_testkit::media` 合成的 PNG、四色图和 HEIC，JPEG/WebP 由它们重新编码得来）：`src/images/tests.rs`（三种格式按字节认、HEIC/AVIF/GIF/PDF/字都不收、截断的 PNG 头；8000 像素和 7 MiB 的边界；没有图片的消息 payload 一字不变；别的设备写来的坏记录占位不越界；同一字节一个文件、改过的文件读不回、坏记录不成路径；一次请求取最新 20 张、32 MiB 以内、本机没有的不占名额）；`tests/images.rs`（看得了图的模型收到三张的字节、对话只记引用不记字节、同样的字节一个文件、之后纯文字的一轮照样带上、换成看不了图的模型时不带字节；看不了图的模型不被调用、Agent 说那一句、只有图片的消息也算一条、DeepSeek 不论能力怎么写都看不了；OpenAI API Key 的模型不论清单说没说都收到字节（`an_openai_api_model_gets_the_bytes_whatever_its_list_says`，S2）；张数、格式、没有那一句时什么都不写；对话被清除后重开书库文件夹删掉，别的不动）。

## 接口

```rust
let runtime = dr_agent::Runtime::new(ws.clone(), driver, tools, Options::default())?;
runtime.recover()?; // 库打开后，开始新运行前
let run = runtime.start(Start { book, conversation, input, config })?;
let control = run.control.clone();
control.steer(text).await?;
control.answer(request_id, answer_json).await?;
control.permit(request_id, true).await?;
control.stop_after_tool().await?;
control.abort().await?;
let terminal = run.finish().await?; // 或非 UI 线程里的 join()
```

- `Driver::stream(DriverRequest, Cancellation) -> BoxStream<Result<DriverEvent>>`：不能阻塞工作线程；丢弃流要取消 I/O。`DriverRequest` 带已同步的整个对话、当前 session/turn/round、冻结的工具描述和运行配置。分片 JSON 的组装归 M28，给运行时的是完整 `ToolCall`。M28 新增原生搜索活动、完整 wire 回放及错误类别，见其模块文档。
- `ToolExecutor::{descriptors, execute}`：执行返回 `Value` 或 `Question`。`ToolContext` 提供书、来源、取消标记、冻结描述和工作区；同步 F3 命令用 `workspace_call()` 转到独立工作线程，保持控制邮箱可响应。helper 拒绝把写命令标成读，并校验显式 `book`、`doc` 归属；它不是完整的 M29 对象作用域检查。
- `events(library, session, after_seq)`：读已提交事件；M31 按事件投出消息和当前请求。没有第二套 UI 消息存储。
- `conversation(library, id)`：读同步投影；文档模型接口与不变量见 [m27-conversation-schema.md](m27-conversation-schema.md)。
- `dr_store::agent`：会话的 `conversation` 保存完整 `conversation:<id>` 文档 id；`agent_append_event` 用 expected_seq 作 CAS，也能通过 `LocalTx` 和创建会话合在一次事务里。
- `Options::stream_flush`：流式文字最多攒多久才落盘，默认 100 ms，零表示每个增量立刻写（见「流式文字分批落盘」）。

`Runtime` 自己开一个后台线程跑 futures，不要求 GPUI 或某一种 async runtime。生产 driver 若依赖 Tokio，应由 M28 自己持有 executor，不能假设这里已有 Tokio 上下文。

## 崩溃与恢复

- F2 原子事务中途进程死亡：书的更新与结算记录一起存在或一起不存在。没有一个只有新正文、没有结算的状态。
- 事务已经提交、`ToolFinished` 还没写：恢复按 session/turn/call 找到结算，补一条 `Interrupted` 工具结果；不重调工具。没有结算也不推断外部插件「肯定没做事」：`ToolStarted` 记着 `external`，补的结果写明远端结果未知（`outcome: "unknown"`），面板在那一次调用上说「不知道做成没有」，由作者决定要不要再来一次。
- 模型流中途死亡：从最后一轮尚未封口的 delta、思考签名、用量与工具提议重建 `complete: false` 的助手消息。未结束调用补中断结果。流式文字分批落盘，最多缺最后一段还没写的文字（见上「流式文字分批落盘」）。
- 已经终止的会话只修复投影，不再加恢复事件。重复 `recover()` 不增加消息或结算；完整重放过、日志没再变的会话不再重放（见上「对话追加与开库恢复」）。
- 旧问题、许可和已接收但尚未应用的插话保留在本机日志；恢复不会自动获得许可、重跑请求或继续写书。M31 要把中断状态与未应用插话显现出来，作者可发起新运行。
- 磁盘写日志失败时，即使正在处理中止指令，也会等已进入的写入结束。若连失败事件也写不下，当前调用返回错误，下一次启动按非终态日志恢复。

## 与旧版的对照

| 旧版 | 新版 |
| --- | --- |
| `protocol.ts` / `transport.ts` 的驱动与接缝 | `Driver` 流；仅进程内一种实现，不保留 sidecar/remote |
| `agent-authored-journal`、`chat-journal-*` 及消息存储 | 本机追加事件日志；UI 从事件推导；同步的是只追加 Loro 对话 |
| 执行控制审计中的问题、插话、两种停止 | 本机邮箱、持久化确认、严格 request identity、写入结算后终态 |
| Yjs/旧表适配和结算层 | F3 同一命令语义 + F2 Loro 更新/结算原子事务 |
| 待审/拒绝写入和权限档 | 不引入；直接写入，历史按来源撤销 |
| 驱动各自调用工具 | 统一工具合同、读组/写屏障、只为插件和付费生图提问 |

没有搬旧数据模型适配，没有新增退役产品，也没有新增界面文案。

## 外壳里的挂接点

本次不改应用入口或界面。M31 在库打开后创建一个 Runtime、先 recover；新聊天创建 ConversationId，后续作者消息沿用它。面板读取日志并把控制送给对应 run；切库、退出前中止并等所有 run 完成，再释放 Runtime、关工作区。不能在 GPUI 主线程调用阻塞的 `join()`。

丢弃 `RunHandle` 会请求中止，避免遗留一个永远等回答的工作线程；这只发出信号，确保写入已经停妥仍要等待 `finish/join`。

M31 接入换库与退出后补充了资源释放边界：只读 future 可取消，但已交给 OS 线程的
`ToolContext` 可能仍持有工作区。线程必须保留整个 context，私有执行 lease 随之释放。
服务先冻结新运行并等待所有 run/start 完成，再等待 `Runtime::drain_tools()`，最后
释放库；这不改变只读调用取消或 `RunHandle` 的完成语义。真实 M29 与 `workspace_call`
读取的阻塞／关闭回归在 `dr-view-agent/tests/lifecycle_read.rs`。

## 测试与证据

测试使用 `dr_testkit::seed::Tiny` 的书和正文、合成模型事件，契约在测试里断言，不提交 JSON 证据，不测忙碌机器上的性能。

- `dr-agent/tests/runtime.rs`：普通轮次、签名思考回放、跨 run 对话上下文、真实 F3 工具写入与来源撤销、投影缺失与结算后崩溃恢复、重复恢复、流异常结束。
- `dr-agent/tests/controls.rs`：提问及过期回答、权限拒绝及过期许可、插件 revision 改变、插话、当前写工具后停止、中止等待写结算、读工具并发与写屏障、结束后的控制拒绝；与完成竞态的插话只有持久确认或明确拒绝两种结果。
- `dr-view-agent/tests/control_delivery.rs`：阻塞真实 Completed 追加调用中的 F2 存储通知时，控制与 close 立即返回，窗口快捷键仍响应；关闭 future 继续等待，放行后真实换库成功。
- `dr-agent/tests/settlement.rs`：写入后重开、按来源撤销；删除直接执行，按 F3 的界面语义让批注暂时浮置，撤销恢复原绑定。
- `dr-agent/tests/crash.rs`：F8 子进程试验台，含六轮随机时序强杀与续写首步确定性强杀回归（覆盖 F2 更新行已插入而结算未插入时强杀回滚、续写子进程尚未报告首条 `durable` 即在事务中途被杀回滚、以及事务刚提交而未及报告 `durable` 时强杀前移一步），逐项核对正文、更新行、结算的 before/after frontiers 及重开结果。
- `dr-agent/tests/failure.rs`：日志写入失败与正在进行的写入同时发生，终态必须等真实写入结算。
- `dr-agent/tests/errors.rs`：协议错误与驱动 panic 后保留已落盘输出、关闭未执行调用、释放活动登记；同库单 Runtime、跨书误用对话无副作用、丢弃 run 自动中止。
- `dr-agent/tests/protocol.rs`：未知或缺失协议版本、断裂序号在投影前拒绝；只读库可以读取已有对话。
- `dr-agent/tests/streaming.rs`（2026-11-13）：上千个增量只写几条，消息、日志折叠和对话与逐条写（`stream_flush = 0`）完全相同，其他事件顺序不变；间隔一小时时，攒着的文字由轮次结束、中止、停止、驱动报错、流里换类型各自带上，紧挨在对应事件之前；流停住时按间隔写出；在两次写之间用 `VACUUM INTO` 拷下库当作崩溃，恢复出的已完成消息和工具结果原样，未完成的消息正好是最后一次写之前的文字；几个会话、两个对话的库，结清后再恢复、去掉标记完整重放，对话都一样，日志变长或标记格式不对的会话会重放。
- `dr-agent/src/journal/tests.rs`：追加新事件不解析已有记录，重放 M 个事件解析 2M 次，同一对话的下一个会话只整篇读一次；增量按块、按时长、按大小、按下一个事件写出，换轮先写上一轮。
- `dr-doc/src/conversation/tests.rs`：两千条的对话里追加不解析已有记录，重放只解析比对的一条；别的设备的记录合进来后索引重建，冲突和重放的结果与整篇读取一致。
- F1 的对话测试：确定创世、追加、相同事件幂等、并发合并、冲突 id、删除/篡改/重排拒绝、未知 payload 保留。
- F2 日志测试：重开、有序 CAS、竞争写入、失败事务不发通知、安全迁移、清除、导入验证回调。
- F3/索引/导出回归：对话不会被正文操作或全文索引误读；远端导入校验只追加；`.driftingbook` 保存对话历史 payload，不把工具结果中的历史 id 当作可执行引用重写。

2026-11-08，macOS 独立 worktree 的最终检查：

| 命令 | 结果 |
| --- | --- |
| `cargo fmt --all --check` | 通过 |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | 通过 |
| `cargo test --workspace --locked` | 通过；日志汇总 1536 passed、19 ignored，包含 M27 的 26 项测试 |
| `cargo xtask check` | 全部门禁通过；审计 0 vulnerabilities、12 notices |
| 仓库根 `pnpm public:check` | 通过 |

全量检查先发现旧备份测试在模拟旧库时没有去掉新增表，已补齐夹具并验证恢复后日志表可用；还发现新 worktree 没有字体，补入并校验六个生成字体与 `provenance.json` 的固定 SHA-256 后，全量重跑通过。字体留在忽略的 `.cache/fonts`，不入库。门禁把 14 份既有测量报告标为过期，本次没有在繁忙机器上重测或提交性能数字；12 条审计提示来自未改变版本的既有锁定依赖。

## 待协调

1. **F1 审核（第十九批已合）**：`DocKind::Conversation`、追加模型及不变量见单独的结构说明。为了让新种类能完整运行，本分支给正文分派补了明确的非正文分支，没有扩大书目/正文模型。
2. **F2 审核迁移 0007（第二十批已合）**：此前迁移未改；hash 门禁已登记。`LibraryOptions.validate_import` 是无模型依赖的回调，F3 安装对话验证器；同步更新走 holder 线程先验证后导入。新增的事务内暂停/检查点仅供 F8 强杀试验，默认关闭。（F2 已审，见第 8 条。）
3. **M28（第二十批已合）**：已实现 driver 和不可变的每次运行配置，见 [m28-model-providers.md](m28-model-providers.md)。原要求：按 `complete` 处理未完成消息；保留签名思考的原始 replay；输出 token/模型配置由 adapter 持有。当前一个 Runtime 绑定一个 driver，接多模型时应扩展不可变的每次运行路由/配置，不能在每轮读取可能被界面改过的全局设置；真实服务手测留给作者。
4. **M29**：从注册表生成工具描述和 schema，处理名称解析、所有参数的书作用域、修订 CAS、上下文筛选；保证只读工具没有副作用，写 future 结束时所有写入都已结束；不要绕过 Actor 或自己重试未知写入。
5. **M31 / F6**：面板投影与运行生命周期挂接、插话未应用提示、中断继续入口。此模块没有 UI 验收要求，也不注册应用 init。
6. **M32 / M33**：插件 revision 稳定性、外部结果内容筛选、付费图片请求使用两种许可合同；没有全局「以后都允许」状态。
7. **M36**：按 `DocInfo.book_id` 把 conversation 文档随书同步；只传 Loro 字节，不能上传本机日志表、权限或结算行号。导入使用 F3 安装的验证回调，不能跳过只追加约束。
8. **F2 审核结果**（2026-11-08，F2 第七轮）。大白话：迁移、事务、清除的做法都对，F2 顺手改了四处小地方，另有几条意见留给 M27、F1、M36。
   - **迁移 `0007` 合规矩**：开库前拍安全快照、门禁 `PINNED` 已登记、只有基线的旧库升级测试和旧备份的升级夹具都覆盖到它，不用改。`agent_event` 对 `agent_session` 的外键是库里第一条外键：没有级联，`forget` 先删事件再删会话，没问题；以后动这两张表要记得外键检查开着。
   - **事务边界没问题**：建会话和追加事件能在同一个 `LocalTx` 里，按序号比较后再写，排在同一把写锁后面，并发写不会分叉；提交后才发事件，回滚什么都不发。每条增量单独一个写事务也不贵：F2 量了 2 万条（`dr-store/tests/agent.rs` 里默认不跑的 `measure_journal_appends`，release，负载 40 多，只作参考），每条中位 0.016 ms、p99 0.15 ms，日志每条约 151 字节；整库读回 2 万条 7 ms。
   - **F2 改了的四处**（各有测试，拿掉改动测试就失败）：
     1. 清除一篇文档时，按会话记下的对话 id 删日志，不再看文档的种类名是不是 `conversation`（dr-store 不认种类名）。
     2. 一本书的最后一篇文档被清除时，这本书各篇文档上的 Agent 结算记录一起删：书已经没了，撤销不了，摘要里可能还引着原文。只删一篇、书还在时，结算照旧留着（会话还要显示）。
     3. `agent_sessions(Some(书))` 改成走 `agent_session_by_book`：原来 `?1 IS NULL OR book_id = ?1` 的写法会扫全表再排序。
     4. 导入验证回调 panic 时，这次导入被拒（`StoreError::Invalid { what: "import" }`），什么都不导入，持有者照常工作；回调万一往文档里写了东西，单独存成 `outside` 一行，不混进导入那一行。
   - **给 M27 的意见**（没改）：
     - `recover()` 每次开库都把所有会话（包括早就结束的）的日志从头读一遍，还打开每个会话的对话文档。一次请求一个会话，常用的作者一年会有上万个，开库会越来越慢。建议只重放没结束的会话；要判断「结束了、投影也齐了」，可以向 F2 要一条「每个会话的最后一条事件」的查询，一条 SQL 就够。（2026-11-13 已做，用的是现有 `local_state` 和按序号的查询，没有新迁移：见「对话追加与开库恢复」。）
     - 日志只增不减。一段两千字的回答大约百来条增量、十几 KB。会话结束、`AssistantMessage` 封口以后，那些增量就重复了；可以结束时删掉，或者定个保留期。要做的话 F2 给一个「删某会话某段序号」的接口，序号不复用。（2026-11-13：增量已分批写，大约每 100 ms 一条；2026-11-19 定量核查确认不设自动裁剪、永久留在本机：见文末「本机会话永久保留核查与外部审计分页」。）
     - 事件的键：插入是 `<会话>/<序号>`，清除时是整个 `<会话>`。监听方按表名分就行，别解析键。
     - 日志在库里，所以跟着整库备份走；在另一台电脑上恢复备份后，没结束的会话会被 `recover()` 标成中断，这是对的。
   - **给 F1、M36（第二十批按 F1 第七轮校正）**：旧的全快照比较已被替换。现在在文档 fork 上试导入并检查新增操作；删除记录、修改身份或缺少因果依赖都会拒绝。被拒的更新不存、不推进同步游标；缺依赖时先补齐再重送，非法操作要显示同步阻塞，不能静默跳过。仍可批量传输来减少 fork 和校验次数。F3 目前把这些错误都包装成 `what: "conversation import"`，M36 不能据此判定永久错误，需和 F1/F3 协调稳定分类。以 [对话结构说明](m27-conversation-schema.md) 的同步约定为准。

## 代码位置

- `next/crates/dr-agent/src/`：`protocol.rs`、`driver.rs`、`tools.rs`、`control.rs`、`runtime.rs`、`journal.rs`；作者消息带的图片在 `images.rs`（CM4a）。
- `next/crates/dr-model/src/conversation.rs`、`dr-doc/src/conversation.rs`：同步对话结构。
- `next/crates/dr-store/src/agent.rs`、`migrations/0007_agent_runtime.sql`：本机日志。
- F3、dr-index、dr-export 中的新文档种类分派，以及相应回归测试。

## M32 补充：外部工具入口与本机审计

M32 的 MCP 入站调用复用同库的 `Runtime`、`ToolExecutor` 和 `tool_gate`。它们没有模型循环，也不创建对话文档或普通聊天日志；M31 的聊天列表因此不需要按来源过滤。MCP 只公开 M29 注册表生成的作者工具，服务端把规范名称和冻结的 revision 包进现有 `call_tool`，书作用域、读后写要求、冲突计数和按来源撤销仍由 M29/F3 执行。

| 接口 | 合同 |
| --- | --- |
| `ExternalStart { client_id, book, connection_epoch }` | `client_id` 为非空、至多 256 字节的授权标识；书与应用选择代次在开作用域时冻结。每条新连接取得独立 session，固定 `turn = 1`；切书后切回也不能复用此前的读覆盖。 |
| `Runtime::open_external(start)` / `AgentController::open_external(start)` | 在后台同步初始化持久 header；控制器用 opening reservation 覆盖尚未返回的初始化，关闭不会漏等。 |
| `scope.call(ExternalCall { name, arguments, revision })` | 同步内存入队，运行时生成 call id；返回 `ExternalCallHandle`，`finish().await` 才确认执行与结算完成。输入 JSON 上限 512 KiB。 |
| `scope.call_checked(request, guard)` | 拿到共享工具锁并写入 Started 后，进入执行器前调用短暂、无 I/O 的授权检查。MCP 在这里复核 grant、当前书和代次，排队时撤权的调用不会执行。 |
| `handle.cancel()` / 丢弃 handle | 发出取消，不丢弃已进入的工作线程；不能据此推断写入未提交。 |
| `scope.close()` | 当场冻结入队并取消待执行调用，后台立即推进清理；返回的 future 等实际工作线程、结算及资源释放。即使调用方不轮询此 future，清理仍继续。 |
| `scope.session()` / `book()` / `connection_epoch()` / `is_closed()` / `is_settled()` | 提供来源与生命周期查询。closed 表示不再接受调用，settled 才表示工作资源已释放；保留已关闭的克隆不会持有 Workspace。 |

外部入口只接受 `ToolPolicy::Local`，执行前重新核对冻结的工具描述和 revision；`Question` 输出明确失败，不能借外部 session 跳过插件或生图许可。`ToolOutput::Stop` 由核心冻结整个作用域；同一连接后续调用得到 Closed，MCP 保留终止记录，要求显式重连，不自动开新 session。写作工具对外部连接不用 `Stop`：和作者撞了是普通的冲突，重新读就能再写（`ToolContext::is_external`）。

外部调用取消后仍等待已经进入的读与写。`ToolContext` 的私有执行 lease 随真实工作线程的最后一个 context 克隆释放；该调用的完成通知先等 Workspace 引用释放，再放开共享工具锁。作用域关闭只等自己的工作，控制器切库/退出则等全部 chat、external scope、opening/read reservations，最后调用 `Runtime::drain_tools()`，再释放库引用。原有聊天读取消语义不变。

审计使用 F2 已有 `local_state` 的两个固定 scope：`agent.external.sessions` 与 `agent.external.events`，不增加迁移。header 格式版本为 1，`source = external_mcp`，含 session、冻结的 start、序号和状态；事件记录 accepted、started、receipts、finished、closed。每次追加通过同一 `LocalTx` 校验 header 的身份、状态和上一序号，将所有事件和新 header 原子提交。创建时在该事务内确认书还存在；header 消失后不得补建，因此已清除的书不会因迟到的调用复活审计。

F2 每行上限仍是 1 MiB。超过 512 KiB 的结果正文在审计中保存明确的 `truncated`、字节数和 SHA-256；所有真实结算引用按每页 512 条拆分，与 finished 同一事务提交，不截断收据。RPC 自身的响应限制由 M32 传输层负责，不能把审计摘要误当成完整工具结果。

`Runtime::recover_external()` 在控制器允许新调用前运行：校验 header 与连续日志；对 accepted 但没有 finished 的调用，按 session/turn/call 读取 F3/F2 的真实结算，补 Interrupted 结果并结束作用域。恢复不执行工具、不恢复读覆盖、不重放未知写入、不生成聊天投影；日志缺页或无法核对结算则报错，保留恢复机会。外部审计随书的本机数据清除，不上传同步。

代码与契约测试：

- `next/crates/dr-agent/src/runtime/external.rs`、`runtime/external/journal.rs`：入口、共享调度、关闭与恢复；`tools.rs`：每次执行的完成 lease。
- `next/crates/dr-agent/src/runtime/external/tests.rs`：Local/Question/Stop、共享锁、冻结 revision、排队后撤权、真实收据恢复、CAS/缺页与超限结果及收据分页。
- `next/crates/dr-view-agent/src/controller.rs`、`tests/external.rs`：开作用域 reservation、真实 M29 读写/撤销、切代次失去覆盖、受阻读写取消结算、关闭后 `try_shutdown`。
- `next/crates/dr-mcp/src/{host,inbound,bridge}.rs`、`tests/inbound.rs`：应用选择与连接生命周期，真实 Unix/回环/stdio 桥的 M29 主链、断线和初始化中的关闭屏障。应用的 F6 挂接在 `dr-view-agent/src/mcp.rs`，外部授权和插件配置的独立边界见 M32 模块文档。

## 本机会话永久保留核查与外部审计分页（2026-11-19）

针对「本机会话和审计事件能否一直留在用户本机、不自动裁剪」做完整数据结构与体量核查，并补齐外部审计的有界分页读取：

1. **表结构与聚簇索引**（`dr-store/migrations/0007_agent_runtime.sql`、`0001_local_baseline.sql`）：
   - `agent_session` 为 `WITHOUT ROWID, STRICT`，主键 `(session)`，建有 `agent_session_by_book (book_id, created_ms, session)` 与 `agent_session_by_conversation (conversation, created_ms, session)`。
   - `agent_event` 为 `WITHOUT ROWID, STRICT`，聚簇主键 `(session, seq)`（外键指向 `agent_session(session)`）：读写单个会话只触碰该会话相邻的 B-tree 叶子页，复杂度 `O(log N + M)`，与库内历史总会话数无关。
   - `local_state` 为 `WITHOUT ROWID, STRICT`，聚簇主键 `(scope, key)`，建有部分索引 `local_state_by_book (book_id) WHERE book_id IS NOT NULL`。
2. **启动恢复不随历史线性变慢**：
   - 聊天会话结清后在 `local_state` 记录 `agent.settled/<session> = "1:1:<seq>"`。下次 `Runtime::recover()` 对已结清会话只做两次 `O(log N)` 主键点查（核对最后序号存在且其后无新行），不解码历史事件 JSON，也不打开 Loro `ConversationDoc`；即使积累 10,000 个已结清会话，启动跳过耗时也在约 8～15 ms 量级。
   - `Runtime::recover_external()` 改为按 `local_state` 主键每页 256 条（`RECONCILE_PAGE`）流式扫描 `agent.external.sessions`：已处于 `Closed`／`Interrupted` 的外部会话直接跳过、不读事件表；仅对崩溃遗留的 `Open` 会话进入 `Journal::reconcile()`，后者同样按 `[ "{session}/", "{session}0" )` 范围每页 256 条校验连续序号并核对未结算回执，彻底消除整表装入内存的无界 `Vec`。
3. **删除对话或清除书时完整回收，且永不进入同步**：
   - 清除单段对话文档（`Library::purge_doc("conversation:<id>")`）在同一个 SQLite 写事务内调 `agent::forget` 删净对应的 `agent_event` 与 `agent_session` 行（`dr-store/src/purge.rs`）。
   - 在「历史」里删对话、清空历史，都是真的清掉（2026-12-28）：先从列表里去掉，随后删它的文字、日志、名字和它带的图片，另一台设备同步到以后也没有了，导出的书里也没有。那段对话正在跑或正被读着的，等那一轮结束、下一次删别的对话、或下次启动时再清。按下删除先问一句（2026-12-29，以前按下就删）：「删除后不能恢复。」；登录着的时候说「其他设备和云端也会一起删除，不能恢复。」，「清空历史」的确认里也加上这句。它的用量跟着没了，本月的数会变小。
   - 清除整本书（最后一篇文档被清除，`book_purged == true`）在同一事务内一并删除该书关联的全部 `local_state`（含 `agent.settled`、`agent.context`、`agent.task.*`、`agent-memory`、`agent.proactive`、`agent.external.sessions`、`agent.external.events`）、全部 `agent_session`／`agent_event` 以及该书各文档上的 `agent_settlement` 记录。所有本机表均不参与远端同步导出。
4. **单轮与年度空间占用**：
   - 流式增量按 100 ms／16 KiB 合并后，一次典型带 2～4 次工具调用的回合在 SQLite 中约占 **12～25 KB**（会话头＋链与结清标记＋`Configured`＋`UserMessage`＋15～30 条合并流式块＋工具调用与结果＋`AssistantMessage`；同步 `ConversationDoc` 另增约 4～10 KB）。
   - 按高强度每天 20 轮 × 365 天 = **每年 7,300 轮**估算，本机 SQLite 每年仅增长约 **90～180 MB**（五年累计仍低于 1 GB）。因此**已结清的本机会话与外部审计事件无需自动定期删除，永久保留在用户本机既安全也不会拖慢启动或日常读写**。
5. **外部审计非破坏性分页读取**：
   - 新增公共只读接口 `dr_agent::external_sessions(library, book, cursor, limit)`（`limit` 为 `1..=200`，按 UUIDv7 会话号倒序即最新优先游标分页，可选按 `book` 过滤）与 `dr_agent::external_events(library, session, after_seq, limit)`（`limit` 为 `1..=500`，按 `after_seq` 顺序分页并校验连续 `seq`）；`AgentController` 在 `ReadLease` 下提供同名的同步方法（在调用它的线程上直接读库，返回 `Result`，不是 future），供后续设置页或诊断按页读取而不把全部历史装入内存。目前产品代码里还没有调用方；界面接入时要放到后台线程调用。
   - 契约测试：`dr-agent/src/runtime/external/tests.rs` 的 `external_audit_pagination_and_paged_recovery_preserve_all_rows_until_book_purge`（覆盖跨 `RECONCILE_PAGE = 256` 的 320+ 条事件崩溃恢复、倒序会话游标分页、按书过滤、事件分页连续性校验及 `book.purge` 精确清理）。
