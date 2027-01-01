# M28 模型接入

交回状态：分支 `codex/m28-model-providers`；最后实现提交 `ded56ed8`（本行交回记录单独提交）；真实账号验收由作者进行，界面接线交 M31。

2026-11-08。实现 M28 任务书（`handoff/m28-model-providers.md`，已随过程文档清理删除，在 git 历史里），接在 [M27](m27-agent-runtime.md) 的进程内驱动接口上。没有新增运行时类型，也不经过旧版 Tauri。

> 2026-11-16（LM 本地模型）：多了第五条路线 `Provider::Local`，接本机或局域网里 OpenAI 兼容的模型服务（Ollama、LM Studio、llama.cpp 这类）。界面按作者定稿（原型第 3 版）由 M31 画，见本页末「自定义服务」一节；自定义 API Key（接网上的服务）作者当时定了不做。
>
> 2026-11-24（CA 自定义服务地址）：作者 11-23 改了主意，11-24 在整窗原型「第五版 网上的地址」上照推荐定完（[chihumyum/Drifting#3](https://github.com/chihumyum/Drifting/issues/3)）。同一条路线也收网上的第三方服务（中转站、聚合服务），只认 `https` 和 OpenAI 兼容的 Chat Completions；界面上这一格改叫「自定义服务」。见本页末一节。

> 2026-12-25（先问同意）：作者没同意把内容发给某一家以前，发给它的请求一个都出不去，谁来调都一样。见本页末「先问作者同意（2026-12-25）」。

> 2026-12-31（对着各家官方文档重新核对）：四条路线和自定义服务的请求、回放、结束原因、错误分类、随包清单都改过一遍，见本页末「重新核对（2026-12-31）」；上面各节写的是改完以后的样子。

## 做了什么（大白话）

- DeepSeek、Anthropic、OpenAI API Key 和 ChatGPT 订阅四条路线共用一个 HTTP 客户端、一个 SSE 解析器；OpenAI 和 ChatGPT 共用 Responses 协议适配器。
- 每次运行开始时保存模型、提供商、思考档位、模型能力、系统指令及作者选择的迭代上限。运行中改设置只影响下一次运行。插话形成新的作者回合，迭代计数重新开始；没有设置上限时不暗加上限。
- 模型列表从提供商获取，按凭据和地址隔离缓存，最长五分钟。获取失败时返回旧版内置清单和失败类别，不悄悄更换已选择的模型。Anthropic、DeepSeek 的能力元数据和 ChatGPT 的目录元数据能冻结进本次运行；OpenAI 仅提供 id 时，不把估算值冒充提供商发布的上限。
- API Key 和订阅令牌经 F7 钥匙串读取。保留 `byok.openai`、`byok.anthropic`、`byok.deepseek`、`oauth.openai-codex` 及旧 Anthropic 键迁移。开发环境仍用当前开发身份的服务名，不能越过身份隔离去读日常应用的凭据。
- ChatGPT 设备码登录、轮询、换取令牌、刷新和退出登录全部由同一个客户端完成。取消登录或退出后，旧的后台钥匙串写入不能把令牌复活。

## 定下的事

**文字边收边显示，会被照着做的内容等整条响应。** 文字、思考和思考签名一到就交给运行时；带工具的响应里，工具调用、用量、搜索活动、回放和结束都等整条响应解析完、检查过终止、用量和工具参数再交。对话请求全都带工具，2026-12-23 以前这样的响应连文字也一起等，作者看到的就是「没有流式传输」：想了很久，整段一下子出来。

**重试只发生在工具调用交出去之前。** 带工具的响应遇到网络、限流和无效样本最多重试六次，间隔从 250 毫秒递增到 4 秒并抖动，`Retry-After` 最多采纳 60 秒。断掉的那一次要是已经显示过字，等新的一次真的来了字（或整段回答），先发 `DriverEvent::Restart`，运行时把这一轮的字收回，再从头显示；重试的都没连上时，已经显示的字留着，后面接失败。没有工具的响应不重试，失败后不重播已经显示的内容。丢弃流或中止运行会取消 HTTP 请求和退避等待。

**思考回放是提供商的原始数据。** 保留签名、加密内容、引用和原始顺序，不自行拼造思考内容。只在同一 session、同一作者回合、最后一条作者消息之后原样发送；历史回合或切换提供商时投影成可移植文字和完整工具调用／结果。DeepSeek 和自定义服务例外：历史回合的也带（DeepSeek 要求请求里有工具时，以前每一轮的 `reasoning_content` 都带回去）。活动工具循环缺少必须的思考回放时失败，不补空签名。

**联网搜索只用原生工具。** Responses 使用 `web_search` 和 `external_web_access: true`；Anthropic 使用 `web_search_20250305`、`max_uses: 5`；DeepSeek 不发送搜索工具。原生搜索不进入本地工具执行器。Anthropic 返回与搜索有关的 400 时移除搜索后重试，并把降级状态保留到当前工具循环结束，避免改变签名绑定的工具列表。已有活动签名回放时若服务端后来拒绝搜索，直接返回不支持，不更改已绑定的工具列表。`pause_turn` 最多续四次，保留每一段消息边界、内容顺序和累计用量；达到限制后不再通过一般重试重新启动这组续接。

**输出上限不混同上下文上限。** Responses 只转发作者显式给出的输出上限，ChatGPT 订阅完全不发送该字段。Messages 要求 `max_tokens`，优先用显式值和冻结的模型元数据，缺少时沿用旧版的模型清单／兜底值。不会用规划器的输入余量当输出上限。

## 请求、响应和 M27 事件

| 路线 | 请求映射 | 响应与回放 |
| --- | --- | --- |
| DeepSeek | Chat Completions；原生 `thinking`、`reasoning_effort`；工具结果用 `tool_call_id` | `content` → `TextDelta`，`reasoning_content` → `ThinkingDelta`；按工具索引拼接完整 JSON；保留整条 assistant 消息，等 finish、usage、`[DONE]` 齐全再完成。开着思考时，没有思考内容的助手消息补一个空的 `reasoning_content`（真模型试过：当前轮缺这个字段会 400，空的可以） |
| Anthropic | Messages；adaptive thinking 和 effort；合并相邻工具结果；缓存断点沿用旧版 | block 增量 → 文字／思考事件；签名 → `ThinkingSignature`；每段完整 assistant 内容进入 `Replay`，包含 redacted thinking、搜索加密结果、引用和工具调用 |
| OpenAI | Responses；`store: false`；函数工具显式 `strict: false`，保留可选参数；系统指令是 `input` 的第一条 `developer` 消息，不用顶层 `instructions`（6.2 起它接在 `input` 后面，进不了缓存）；GPT-5.4 及以后，历史回合的助手消息带 `phase` | summary → 思考，output text → 文字；函数参数完成后生成 `ToolCall`；完整有序 output 进入 `Replay`，保留 encrypted reasoning |
| ChatGPT | 同 Responses，系统指令仍在 `instructions`；设备码 OAuth 与旧 Codex 请求头；不加输出上限 | 同上；终止输出为空时仅从唯一、连续的 `output_item.done` 索引重建；有缺口或重复则失败 |

原生搜索的 `ProviderTool` 记录 id、搜索／打开网页、开始／完成／失败及可用的查询或 URL。传输层从活动回放补回查询，跨暂停和模型轮次仍保留搜索词；面板按 id 合并活动。它与本地 `ToolProposed`／`ToolFinished` 分开，不占本地工具写入或审批路径。

**跨消息的提示词缓存**（2026-12-23）：请求最前面的结构说明记录（`payload.leading`，`session` 是对话 id）在作者的下一句里不变，各家这样留住它：

- Anthropic：这条记录末尾多一个 `cache_control`，连同工具、系统指令、最新一条消息共四个，正好是上限。保留时间仍是默认的 5 分钟，命中会续。
- OpenAI API：GPT-5.6 及以后默认只在最新一条消息末尾写缓存，所以这条记录带 `prompt_cache_breakpoint: {"mode":"explicit"}`；更早的型号自己按间隔写，不支持这个字段，不发。
- ChatGPT 订阅：官方文档没提订阅后端认不认这个字段，不发，新型号能不能跨消息命中没有保证。
- 两条 OpenAI 路线的 `prompt_cache_key` 改成按对话算（`conversation::cache_scope`）；原来按 session 算，作者每发一句就换一个。
- DeepSeek 和本地服务没有要加的字段，只靠开头相同。

没有用真实账号量过。测试：`transport.rs` 的 `a_leading_record_is_cached_across_the_authors_messages`、`responses.rs` 的 `only_models_that_take_a_cache_breakpoint_are_sent_one`。

`Replay` 先进入本机日志，随 `AssistantMessage` 投影进会话文档；重放修复也保留它。搜索降级标志是回放元数据，不污染原始 wire items。`Usage` 保留输入、输出、缓存读取、缓存写入和推理 token；Anthropic 的 input 是未缓存输入，缓存读写单列，和旧版一致。

错误投影为 `Authentication`、`Quota`（问得太勤或这段时间的额度用完，过一会儿再来）、`Balance`（没有余额了，等也没用）、`Network`（连不上）、`Service`（连上了，服务商自己出错或太忙：5xx、`overloaded_error`，可以重试）、`Unsupported`、`Length`（回答写到了模型一次能写的上限）、`TooLong`（问的内容超过模型一次能读的长度）、`Refused`（服务商的安全规则拒答）、`Region`（服务商不对这个地区提供服务），另有无效响应和取消。除了 `Network`、`Service`、`Quota` 和无效响应都不重试：同样的问题还会停在同一个地方。`TooLong` 由运行时接手：还没出字也没调工具时，把对话压到一半的篇幅再问一次，还不行才报错。流正常给完、只缺结尾的 `[DONE]` 一行，算完整的回答。`Event::ModelFailed` 提供稳定类别给面板；HTTP 正文、Key 和令牌不进入错误文本、日志或会话。已知认证状态不会因为错误正文断流而变成可重试网络错误。

## 接口与外壳里的挂接点

- `dr_agent::Start.config: RunConfig`：启动时按值接收，工作线程及每次 `DriverRequest` 共享只读快照。`Configured` 事件保存这份配置。
- `catalog::ModelInfo::run_config(thinking)`：检查模型所支持的档位并冻结能力；调用方填入系统指令、显式输出上限及偏好中的 `max_model_rounds`。M37 后续同步偏好，不改变进行中的配置。
- `HttpClient::new()`：应用持有一份，传给 `ProviderDriver`；`raw()` 给模型目录和 OAuth 复用，`spawn()` 让 GPUI 调用方把网络任务放进共享执行器。不要为每家另建客户端。它的两个客户端（云端、登录、目录用的和本机模型长等待用的）都加了 `dr_platform::proxy::system()`（NP，2026-11-24）：四家提供商、订阅登录和网上的自定义服务（CA）走系统设的代理，本机和局域网的模型服务（`local` 认成本机和局域网的地址）一律直连，每个请求各自判断。见 [F7「第六轮」](../foundations/f7-platform.md#第六轮联网跟着系统代理走np2026-11-24)，回归 `tests/system_proxy.rs`。
- `Credentials::new(Arc<SecretStore>)`：由外壳当前身份创建 SecretStore。登录信息不放进 `RunConfig` 或会话。
- `ProviderDriver::new(http, consents, credentials)`：作为 M27 唯一驱动实现，按请求内的 provider 分派；`consents` 是作者同意过的那几家（见本页末「先问作者同意」）。`oauth()`、`credentials()` 给 M31 连接流程使用；API Key 应先检验成功再保留。密钥管理的界面范围仍按 M31 任务书。
- `CatalogCache::list`／`list_chatgpt`：模型选择器读取目录，缓存隔离凭据、提供商、地址和订阅账号；ChatGPT 支持 ETag、304 及受五分钟限制的服务端缓存策略。
- M31 接真实窗口、连接按钮和设置。M28 没有新增 UI 文案、路由或应用启动代码。

## 验收

契约证据全部是 Rust 测试，不提交响应 JSON 或真实服务录音：

- 三个协议的合成流覆盖文字、思考、分片工具参数、搜索、错误、断流、签名／加密回放和未知扩展字段。
- 本机 HTTP 服务覆盖四条路线、请求头、跨字节分片、带工具的响应先显示文字、断掉后收回重来、工具调用不重复、没有工具时可见文字不重播、尾部损坏帧、取消、搜索降级、续接上限、跨轮工具列表和错误脱敏。
- 本机 OAuth 服务覆盖设备码、轮询、交换、刷新共用锁、取消、退出登录；钥匙串写入的取消竞态有独立回归。
- 模型目录覆盖列表解析、能力、分页、五分钟过期、凭据隔离、兜底、订阅 ETag 和缓存策略；能力快照拒绝不支持的档位。
- 测试专用系统钥匙串服务验证旧 `keyring` 写入 → F7 读取，及反向读取，包含旧 Key 名和 OAuth JSON；不读取作者现有服务项。该测试单独启用，结束后清理。
- M27 回归新增配置冻结、作者迭代上限、搜索活动及回放持久化；已有写入落盘、取消、崩溃修复和撤销测试继续运行。

本轮 macOS 验证通过：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（1586 通过、20 忽略）、`cargo xtask check`、`pnpm public:check`。M28 自身 49 项自动测试通过，另有 1 项测试专用系统钥匙串兼容测试单独启用并通过；M27 运行时回归 27 项通过。审计无漏洞，12 条现有依赖提示；14 份已有性能证据仍陈旧，本轮没有重测或刷新它们。未测试真实 API Key、订阅账号或模型可用性；不据此声称真实服务已验收。

## 与旧版的差异和待协调

1. 三种协议共享 Rust HTTP／SSE，不再经 renderer／Tauri 字节转发。ChatGPT 仍是实验订阅路线，其兼容版本、请求头和设备流程沿用旧客户端；不是官方第三方稳定接口声明。
2. 旧版活动回放放在驱动内存，新版随不可变会话消息持久化，发送时仍严格遵守活动回合边界；M36 随会话同步，本机事件日志不上传。
3. 模型路由和能力在 `Start` 时冻结，运行时不读界面全局设置。作者迭代上限已经接通，设置入口及账号同步分别交 M31／M37。
4. 本模块没有真实账号前置依赖；真实订阅登录、API 权限、提供商动态目录和联网搜索的现场验收由作者完成。Windows 的系统钥匙串实机验证交 M43；本轮只在 macOS 执行了系统兼容测试。

## 代码和依据

- `next/crates/dr-agent-providers/`：公共传输、SSE、错误、三个协议、目录、凭据和 OAuth。
- `next/crates/dr-agent/src/config.rs`、`protocol.rs`、`runtime.rs`：配置冻结、搜索事件、回放与错误投影。
- 行为标准：旧版 `runtime/drivers/`、`agent-provider-contract.ts`、`byok_models.rs`、`codex_models.rs`、`codex_oauth.rs` 和 [provider extension protocol](../../agent-runtime/provider-extension-protocol.md)。
- Responses 的增量、完成事件和终止输出形状也核对了 [OpenAI 官方流事件文档](https://developers.openai.com/api/reference/resources/responses/streaming-events)。

## 图片（CM4a，2026-11-24）

作者消息带的图片（存法、上限、哪些随请求走见 [M27「图片」](m27-agent-runtime.md#图片cm4a2026-11-24)）怎么写进各家的请求、哪些模型算看得了图。各家写法照各自官方文档（2026-11-24 查）：Anthropic 的 [Vision](https://platform.claude.com/docs/en/build-with-claude/vision) 与 [List Models](https://platform.claude.com/docs/en/api/models/list)；OpenAI 的 [Images and vision](https://developers.openai.com/api/docs/guides/images-vision) 与 [List models](https://developers.openai.com/api/reference/resources/models/methods/list)；ChatGPT 订阅的模型清单字段照 OpenAI 开源的 Codex 客户端（`codex-rs/protocol/src/openai_models.rs` 的 `input_modalities`）；Ollama、llama.cpp、LM Studio 照各自仓库或网站的文档。

**写法**（`src/images.rs` 先把一条作者记录分成「字」和「随请求走的图片」，各家再写成自己的样子；没有图片的消息照旧，一个字节都不变）：

| 路线 | 有图片时作者消息的 `content` |
| --- | --- |
| Anthropic Messages | 先图片后字：`{"type":"image","source":{"type":"base64","media_type":…,"data":…}}` 每张一块，再一块 `{"type":"text"}`（字是空的就不写这块，Anthropic 不收空的文字块）。缓存断点照旧打在最后一块上 |
| OpenAI Responses、ChatGPT 订阅 | 先字后图片：`{"type":"input_text"}`，每张一个 `{"type":"input_image","image_url":"data:<mime>;base64,…"}`，`detail` 不写（默认 `auto`） |
| 本地模型（Chat Completions） | 先字后图片：`{"type":"text"}`，每张一个 `{"type":"image_url","image_url":{"url":"data:<mime>;base64,…"}}`（Ollama 两种写法都收；llama.cpp、LM Studio 收这种） |
| DeepSeek | 和本地模型一样（清单说能看图的型号；真模型试过） |

没随请求走的图片（模型看不了图，或这台设备没有字节、超了一次请求的上限）在作者的字后面各成一行英文给模型：`[The author attached an image (PNG, 640×400 px) here. The current model cannot view images, so it was not sent.]` 或 `… It is not included in this request.]`，让模型知道那里有过一张图。

**哪些模型算看得了图**：按各家模型清单接口给的能力字段认，清单没说的当看不了（`ModelInfo.image_input`、`LocalModel.image_input`，`None` 即否；冻结进 `RunConfig.capabilities.image_input`）；只有 OpenAI API Key 这条路线按路线认（`RunConfig::sees_images`）：

| 路线 | 怎么认 | 现在的结果 |
| --- | --- | --- |
| Anthropic | 清单每行 `capabilities.image_input.supported` | 清单说能的能；清单没取到（只有内置清单）时不能，所以带图发送前界面先取一次清单（M31） |
| OpenAI API Key | `/v1/models` 每行只有 `id`、`created`、`object`、`owned_by`、`shutdown_date`，没有能力字段 | **一律能**（作者 2026-11-24「都按照你的推荐来。」，S2；和 0.1 一样）：`RunConfig::sees_images` 对 OpenAI 路线恒为是，不看清单、内置清单还是冻结的值。模型真收不了图时服务会报错，照现有的报错路径显示 |
| ChatGPT 订阅 | 订阅清单每行 `input_modalities` 里有 `image` | 写了的照写的：有 `image` 的能、没有的不能；**行上没有这个字段的能**（作者 2026-11-24「都按照你的推荐来。」，S2；和 OpenAI 开源的 Codex 客户端一样，它的缺省是文字和图片）；字段写成别的（不是列表、`null`）当没说、不能。清单没取到（只有内置清单）时照旧不能 |
| DeepSeek | 清单每行 `input_modalities` 里有 `image`（2026-12-31 起；以前清单没有这个字段，一律看不了） | 照它说的；没说的不能 |
| 本地：Ollama | `POST /api/show` 的 `capabilities` 里有 `vision` | 有的能，问过但没有的不能；只问前 64 个模型（照旧），其余不能 |
| 本地：LM Studio | `/api/v0/models` 每行 `type` 是 `vlm` | `vlm` 能、`llm` 不能 |
| 本地：llama.cpp | `/v1/models` 每行 `architecture.input_modalities` 里有 `image`；较旧的服务没有这个字段时看 `/props` 的 `modalities.vision` | 照它说的 |
| 本地：认不出的服务 | 行上的 `architecture.input_modalities`（OpenRouter）、`input_modalities`、`supports_image_in`（Kimi）、`capabilities.vision`（Mistral） | 照它说的；都没有就不能 |

内置清单（0.1 的那份，取清单失败时的兜底）一律不说能看图（OpenAI 路线照上表还是能）。设置里存的本地服务清单（`LocalServerModel.image_input`）只有这次改动以后问过的才有这个值，以前存的要等下一次重问清单（打开模型菜单时）。

**测试**（对着本机假服务，不连真服务）：`tests/transport.rs` 的 `each_protocol_writes_images_its_own_way`（Anthropic 看得了图有字、只有图、看不了图三种，OpenAI、ChatGPT 订阅各一种，DeepSeek 看得了和看不了两种；对上面那张表逐字核对，base64 和发出去的字节一致，看不了图时请求里没有字节）；`tests/local.rs` 的 `what_each_server_says_about_images_is_what_counts`（Ollama 的 `vision`、LM Studio 的 `vlm`/`llm`、llama.cpp 的 `input_modalities` 和 `/props` 四种组合、认不出的服务）和 `a_local_model_that_sees_gets_image_url_parts`；`tests/auth_catalog.rs` 的 `only_a_list_that_says_so_makes_a_model_take_images`（Anthropic 说能、说不能、`capabilities: null`；OpenAI 的清单和内置清单都不说，冻结以后 OpenAI 的都看得了，Anthropic 的内置清单看不了；DeepSeek 清单说能、说不能、没说三种；订阅清单 `input_modalities` 写了有图、写了没图、没写、写成字符串、写成 `null` 五种，没写的能看图），各自冻结进运行配置后 `sees_images` 对得上；`dr-agent` 的 `config::tests::which_runs_see_images`（五条路线、清单说能／说不能／没说）。**没调过任何真实模型**：三家和订阅、本地软件的真实服务都没验过。

## 看图请求（view_asset，2026-12-17）

2026-12-17 作者定（r1217 AG2）：Agent 能看素材库里的图片和 PDF 页（0.1 的 `view_material`；工具本身见 [M29](m29-agent-tools.md) 文首）。看图用**当前对话的同一个模型、同一条路线另发一次请求**（下面叫「看图请求」），不是把图片塞进工具结果。

**看图请求长什么样**（`dr_agent::look`，由运行时在这一组工具跑完后发出，不占共享调度器）：

- 用途 `RequestPurpose::SingleRequest`：不带工具、不联网搜索、不开思考（总在思考的模型照各家适配器的规则退回）。
- 系统提示是 0.1 的看图提示原文（`look::SYSTEM_PROMPT`），输出上限 4000 token（`look::MAX_OUTPUT_TOKENS`，0.1 的 `VISION_MAX_OUTPUT_TOKENS`）；ChatGPT 订阅路线照旧不写输出上限。
- 一条作者消息：先一行字说这是素材库里的哪张图、或哪个 PDF 的第几页（共几页），空一行，接作者的问题（没问就用默认的「把整张图说一遍、能读出来的字逐字抄下」）；后面是 1–4 张 JPEG。图片的写法就是上面「图片」那张表（作者消息带图同一条路，各家一样）。
- 模型回的字（最多 64 KiB）放进工具结果的 `answer`，回到对话里；图片字节不进 journal、不同步、不存。这次请求的用量不记进对话（和 0.1 一样）。中途作者停下，这次调用按取消结算；模型报错、回了空的、想调工具，调用都是错误。

**为什么另发一次（乙），不放进工具结果（甲）**：

| | 甲：工具结果里带图 | 乙：另发一次看图请求（选这个） |
| --- | --- | --- |
| 各条路线 | 本地模型的 Chat Completions 工具消息只收字；OpenAI Responses／ChatGPT 订阅的 `function_call_output` 带图各家支持不一，要一家一家另写、另测 | 四条看得了图的路线都走 CM4a 已经测过的作者消息带图写法，一样的代码 |
| 对话里存什么 | 图片要跟着工具结果进 journal、跟着同步，或者另做一套「只在这次请求里」的结果 | journal 只存回来的字 |
| 和 0.1 | 不一样 | 一样（0.1 的 `runVisionRequest`） |

代价：多一次请求的时间和费用，回答是模型转述的字，后面几轮不能再看原图（要再看就再调一次）。

**看不了图的模型**：哪些模型看得了图就是上面那张表（`RunConfig::sees_images`；OpenAI API Key 一律能、ChatGPT 订阅清单没写的能，都是 11-24 作者定的）。看不了的不发请求，工具调用直接以错误结束，原话是：`The current model (<模型>) cannot view images, so nothing was looked at. To have the pictures looked at, the author switches this conversation to a model that can see images and asks again.` 外部 Agent 的会话（入站 MCP）没有模型可问，`view_asset` 也不在入站目录里。

**上限（照 0.1）**：一次最多 4 页 PDF（`pages` 认 `"3"`、`"2-4"`，`-`、`–`、`~`、`至`、`到` 都算；后页超出时截到起页后第 4 页、再截到总页数，起页超出总页数是错误）；图片和 PDF 页都缩到长边不超过 1600 px，PDF 页渲染倍率最多 3 倍，透明处垫白，JPEG 质量 85。PDF 用 `dr-view-material` 已有的 hayro 渲染（带中文后备字体）。

**测试**（只用合成数据和脚本模型，没调过真实模型）：`dr-agent/tests/look.rs`（看得了图的模型收到一次单独的请求：没有工具、系统提示和上限对、图片在作者消息里，回答进结果；看不了图的不发请求、结果说看不了；模型报错或回空是错误）；`dr-agent-providers/tests/transport.rs` 的 `a_look_carries_its_pictures_on_every_route_that_sees`（Anthropic、OpenAI、ChatGPT 订阅各家写法与上限）、`tests/local.rs` 的 `a_look_reaches_a_local_model_that_sees`；`dr-view-agent/tests/view_asset.rs`（2400×1200 的图缩成 1600×800 的 JPEG；三页 PDF 问 `2-9` 送第 2、3 页，高 1600；看不了图的模型只有两次请求；找不到的素材、超出的页码在看之前就报错）。

## 自定义服务（本地模型 LM 2026-11-16；网上的服务 CA 2026-11-24）

作者 2026-11-16 定稿、说「做」：Agent 能用本机或局域网里部署的模型。交回后的七处同日定（「都按你倾向的」），本模块跟着改了两处：滤完一个不剩不再当「没有清单」，「测试连接」真发一句。2026-11-23 作者改主意、把网上的第三方服务也放进来，2026-11-24 在原型「第五版 网上的地址」上五处都照推荐定（「自定义服务地址按照你的推荐来就行。」），定了的十处在下面和 M31 同名一节。代码里的名字（`Provider::Local`、`local::*`、`byok.local.*`）没改。

**大白话。** 作者在连接格里粘贴一个地址：本机或局域网的（比如 `http://localhost:11434`），App 去问这台服务有哪些模型，认出是哪种软件，把能用的模型放进模型菜单；网上的（比如 `https://api.example.com/v1`），App 照样问一次清单，确认服务在、Key 对，但不把清单列出来，让作者自己填模型名。发消息时走同一个 HTTP 客户端和 SSE 解析器，只是请求发到那台服务、用通用的 Chat Completions。

**能填什么地址。** 本机（`localhost`、`*.localhost`、`127.0.0.0/8`、`::1`）和局域网（`10/8`、`172.16/12`、`192.168/16`、`*.local`）`http` 或 `https` 都行；别处都算网上的（`Reach::Internet`），只收 `https`，`http` 是 `AddressError::NeedsHttps`。2026-12-02 起（作者决定统一）`local.rs` 直接复用 `dr_platform::proxy::reach`，自定义服务地址判定与 NP 的代理直连规则完全合一（`*.localhost` 同属本机且显示时保留子域名）。带用户名密码、查询串或 `#` 的不收（`Invalid`）。没写协议的：本机和局域网的当 `http://`，网上的当 `https://`（作者 2026-11-24「都按照你的推荐来。」，S2；以前一律当 `http://`，只填 `api.example.com` 就被说「网上的地址要用 https」）；写了 `http://` 的网上地址照旧是 `NeedsHttps`；标准端口（`http` 80、`https` 443）不写进 `display`。规则只有一份（`local::LocalAddress::parse`），传输层发请求前用同一条规则再查一次冻结进运行的地址（`local::validate_endpoint`：网上的不是 `https` 就拒），手改设置文件也放不宽。`local::on_the_internet` 是给表单用的：打出来的地址是不是网上的（`http` 也算），决定密钥框要不要自己出来。四家原来的端点检查（HTTPS 或本机）不变。

**地址后面接什么（2026-12-31 改）。** 只填域名（或只多一个 `/v1`）的，接口在 `/v1` 下面，由 App 补上；带别的路径的一律照原样用，只在后面接 `/chat/completions`、`/models`。各家给的地址不都以 `/v1` 结尾：Gemini 是 `…/v1beta/openai`，智谱是 `…/api/paas/v4`，豆包是 `…/api/v3`；以前硬加 `/v1`，这几家连不上。把整条 `…/chat/completions` 贴进来也行，尾巴会去掉。Ollama、LM Studio、llama.cpp 自己的接口（`/api/…`、`/props`）在去掉末尾 `/v1` 的地址上问。

**问模型清单（`local::discover`）。** 先 `GET` 模型清单：连不上 → `Unreachable`；401／403 → `Unauthorized`；别的回答但不是清单（404、500、不是 JSON、没有 `data` 数组）→ `NoList`，界面改问模型名；给了清单、但滤完一个不剩（只有嵌入模型和确知不会用工具的，或清单是空的）→ `NoToolModels`，界面写「这台服务上没有能用工具的模型」、不连上（作者 11-16 定，乙）。认软件看各自独有的接口：`/v1/models` 的行里 `owned_by` 是 `llamacpp` 是 llama.cpp；`GET /api/version` 回 `{"version":…}` 是 Ollama；`GET /api/v0/models` 的行带 `type`（`llm`／`vlm`／`embeddings`）是 LM Studio。认不出就没有名字。
- 上下文：Ollama 读 `POST /api/show` 的 `model_info["<架构>.context_length"]`，LM Studio 读 `max_context_length`，llama.cpp 读 `/props` 的 `default_generation_settings.n_ctx`（它实际开的大小），别的服务读行上的 `max_model_len`／`context_length`／`max_context_length`／`context_window`（Groq）。前两种是模型上限、不是运行时实际开的大小，所以设置里能手改（M31）。
- 嵌入模型不进清单：Ollama 看 `capabilities` 里只有 `embedding`，LM Studio 看 `type == "embeddings"`，别的服务看名字里有没有 `embed`。
- 服务确知不支持工具的不进清单：Ollama 的 `capabilities` 是数组且没有 `tools`，OpenRouter 的 `supported_parameters` 里没有 `tools`，Mistral 的 `capabilities.function_calling` 是否。LM Studio、llama.cpp 不报，就都留着。
- `/api/show` 最多问 64 个模型；清单最多 2000 行（OpenRouter 现在就有近 500 个）；每个探测 5 秒、清单 10 秒超时。
- `local::check`：问一次 `/v1/models`，除 401／403 以外的任何回答都算服务在。它是「测试连接」的第一步：连不上就是「连不上这个地址」，被拒是「密钥无效」。第二步由 M31 发一句「Return exactly OK.」给这台服务现在选的模型，模型回了话、正常结束才算「可用」（作者 11-16 定，乙）。
- 网上的服务照样走 `discover`（认软件、读上下文的规则都一样，认出 Ollama 这类就照旧用软件名）；不把清单列出来是 M31 的事（`Probe::AskName`，清单留着给手填的模型名查上下文）。`discover`、`check` 现在收 `&HttpClient`（原来是 `&reqwest::Client`），请求地址都经 `HttpClient::destination`。
- **等候上限 `local::MODEL_WAIT` = 5 分钟。** 本地软件第一次用某个模型要先把它读进内存，大模型常要几十秒到几分钟，第一个字节之前什么都不发。所以「测试连接」等这一句最多 5 分钟（不用四家的 90 秒），过了就是请求失败那句；本地对话也走一个读超时 5 分钟的客户端（`HttpClient` 里给本地单独建的那个，连接超时、不重定向、不自动重发和共用的一样），四家照旧 90 秒。「连接」本身只问清单，照旧快。

**请求和响应（`chat.rs`）。** 形状同 DeepSeek 的 Chat Completions，但不带 DeepSeek 专有的 `thinking`、`reasoning_effort`，不发联网搜索，`tool_choice` 不写（默认 auto）；输出上限只在 `RunConfig.max_output_tokens` 明确给出时才发 `max_tokens`；服务回 400 说要用 `max_completion_tokens` 的（转接 OpenAI 新型号的服务），换成那个名字再问一次。响应宽松一些，但截断仍然失败：
- 思考：`reasoning_content` 或 `reasoning` 字段，正文写成分块时的 `thinking` 块（Mistral），或者正文开头（还没出现可见文字之前）的 `<think>…</think>`，都变成 `ThinkingDelta`，跨任意分块边界拆对；可见文字之后的 `<think>` 只是字。
- 工具调用：缺 `index` 时有 `id` 按 `id` 认，没有就接上一个；缺 `id` 时补成 `call_<回合>_<轮次>_<序号>`，和这段对话里已有的重了就在后面加上回合和轮次（同一次运行里两个调用不能同名；以前每轮都补成 `call_0`，第二次调工具就中断）；`arguments` 是对象也收、空串当 `{}`。较旧的服务用 `stop` 结束工具调用，也收。同一个 `index` 换了 `id` 的算另一个调用（Gemini 会这样）。
- 用量可以没有（记 0）；`[DONE]` 前没有 `finish_reason`、`length` 截断、参数不是 JSON 对象、断流，都照旧失败、不发布事件。最后一行没有空行收尾的，当完整的一行。
- 结束原因按各家写法分：`content_filter`、`sensitive` 是拒答，`model_context_window_exceeded`、`model_length` 是太长，`network_error`、`insufficient_system_resource`、`aborted`、`error` 是服务商出错（可以重试）。

**服务随回答一起给的东西带回去（2026-12-31）。** 很多家要求，调完工具再问的时候，把它上一步的思考和签名原样带回来，不带就拒绝或者答得差。以前一律不带。现在收到什么带什么，存在 `Replay` 里，只发给同一个服务的同一个模型：

| 谁 | 带回去的 |
| --- | --- |
| DeepSeek、Kimi、智谱、MiniMax、通义、llama.cpp | `reasoning_content`（来时是空的也带空的） |
| Ollama、Groq | `reasoning` |
| OpenRouter | `reasoning_details`（同一段的碎片拼好，加密的一条不动） |
| 豆包 | `reasoning_content` 和 `encrypted_content` |
| Gemini | 工具调用上的 `extra_content`（思考签名） |
| Mistral | `content` 分块里的 `thinking` |

- 思考的字不重复存，`Replay` 里只记它是从哪个字段来的，所以小上下文的本地模型估长度时不会算两遍。
- 写在正文 `<think>` 里的思考不带回去。
- 有的服务不收自己发出来的这些字段：回 400 或 422、而且说的就是这些字段时，去掉它们再问一次，记在 `Replay.drop_thinking` 上，这段对话以后都不再带。

**Key。** 钥匙串里一个服务一条，`byok.local.<服务 id>`；服务 id 是 App 自己生成的不透明 id，不是地址。没存 Key 就不带 `Authorization`（不像三家那样按 401 失败）。作者给过 Key（路线里的 `has_key`）、钥匙串里却读不到，就什么都不发，按 401 说要重新连接（2027-01-01；以前不带 Key 照样把整个请求发出去）。`Credentials::local_candidate` 只在内存里试。Key 只发给存它的那一台：运行按路线里的服务 id 取 Key、发到同一条路线的地址；两个客户端都不跟重定向（`redirect::Policy::none()`），3xx 照失败处理，Key 不会跟到别的主机（`src/internet_tests.rs` 守住）。设置里「改地址」不打开密钥框时 Key 跟着这台服务去新地址，是 M31 11-16 定的（作者的选择，原型第五版照旧）。

**路线和配置。** `ModelRoute.local: Option<LocalRoute { server, base_url, has_key }>`，只有 `Provider::Local` 带它（`RunConfig::validate` 检查两边对得上）；旧的路线读出来照旧，序列化时不多写字段。地址和模型一起冻结进这次运行，运行中改设置只影响下一次。`catalog` 对 `Local` 没有内置清单（`bundled_models` 为空），本地的清单由 M31 存在本机。

**网上的服务怎么测（`test-support`）。** 假服务只能起在回环地址上，又只说明文 HTTP，网上的 `https` 地址走不到它。所以 `HttpClient` 在 `test-support` 特性下（和本 crate 自己的单元测试里）多一个 `with_stand_in(origin, stand_in)`：发往 `https://api.example.com` 的请求改发到回环上的假服务，像注入了一条域名解析；地址规则、`display`、名字、`validate_endpoint` 看到的仍是 `https://api.example.com`。只改「本地」这条路线的请求（`local::*` 和 `Provider::Local` 的对话），在 `validate_endpoint` 之后才换。特性只由别的 crate 的测试和验收例程打开（`dr-view-agent` 和 `app/drifting` 的 dev-dependency），不进任何正式构建；没打开时 `destination` 原样返回。本 crate 用到替身的测试放在 `src/internet_tests.rs`（单元测试，`cfg(test)` 就有替身）：本 crate 对自己的 dev-dependency 是依赖环，hot-reload 门禁不收。

**测试。** 全部对着本机假服务（`tests/local.rs`、`src/internet_tests.rs`），不连真实服务：
- `ollama_is_recognized_and_only_tool_models_are_offered`：认出 Ollama，gemma3（没有 tools）和嵌入模型不进清单，上下文读对，不带 Key 时没有 `Authorization`。
- `lm_studio_and_llama_cpp_are_recognized_by_their_own_endpoints`、`an_unknown_server_keeps_its_address_name_and_row_context`。
- `no_list_wrong_key_and_nothing_listening_are_told_apart`：`NoList`／`NoToolModels`／`Unauthorized`／`Unreachable` 分清（空清单、只有嵌入模型是 `NoToolModels`），`check` 对没有清单的服务也算可用。
- `an_ollama_with_only_models_without_tools_has_none_to_offer`：只装了 gemma3 和嵌入模型的 Ollama 是 `NoToolModels`，两个都问过 `/api/show`。
- `a_local_chat_goes_to_its_own_server_without_a_key_or_deepseek_fields`：走那台服务的 `/v1/chat/completions`，不落到四家的端点；`<think>` 成思考；存了 Key 才带 Bearer；工具调用照收。
- `plain_http_to_the_internet_or_a_route_without_a_server_is_refused_before_any_request`（CA 前叫 `a_route_off_this_network_…`，原来拒的是 `https://api.example.com` 和 `http://8.8.8.8:11434`；`https://api.example.com` 现在收了，换成不会有人应答的地址 `http://203.0.113.7:11434`、`ftp://…`、带用户名密码的）：缺服务的路线也在请求前拒绝；没人监听时按网络错误失败。
- `src/internet_tests.rs`（CA，单元测试，用替身）：`plain_http_to_the_internet_is_refused_before_any_request`：网上的 `http`、`ftp`、带用户名密码的地址在请求前拒绝，挂在这些地址上的替身一个请求都没收到。
- `an_address_without_a_scheme_reaches_a_service_on_the_internet_over_https`（S2，同一文件）：只填 `api.example.com/v1` 是 `https://api.example.com`、`Reach::Internet`，清单经替身问到。
- `a_service_on_the_internet_is_listed_and_chatted_with_over_https`（CA，同一文件）：`https://api.example.com/v1` 是 `Reach::Internet`、`display` 是 `api.example.com`；没 Key 是 `Unauthorized`，带 Key 问到清单（嵌入模型滤掉、`context_length` 读到）；对话发到它的 `/v1/chat/completions`、带 Bearer、不带推理和搜索字段。
- `a_key_goes_only_to_its_own_service_and_never_along_a_redirect`（CA，同一文件）：网上服务对清单和对话都回 307 指向另一台假服务：对话失败、清单是 `NoList`，另一台一个请求都没收到，发出去的只有这台自己的 Key；另一台自己的路线只带它自己的 Key。
- `tests/system_proxy.rs` 的 `providers_take_the_system_proxy_and_a_local_model_server_never_does`（NP 写的，CA 并进来以后加了一段）：假代理当系统代理重跑一遍，本机的模型服务直连；网上的自定义服务的清单（共用客户端）和对话（5 分钟那个客户端）都只到假代理（两条 `CONNECT api.example.com:443`），假代理自己拒掉，什么都没出这台机器。
- 单元测试：`local.rs` 的地址规则（本机、局域网、网上 `https`、网上 `http`、坏地址各一组，CA 前是「本机、局域网、网上被拒、坏地址」；S2 起不写协议的 `api.example.com`、带端口和路径的、IP、IPv6、单标签主机名补成 `https`，本机、局域网、`*.local` 补成 `http`，`api.example.com` 从「网上 `http`」那组挪到收下的那组，写了 `HTTP://` 的照旧拒；不写协议但带用户名密码、查询串、`#` 的照旧不收），`chat.rs` 的 `<think>` 逐字节分块、两种思考字段、缺用量、宽松的工具调用和各种截断，`credentials.rs` 的一服务一条 Key。

**待协调。**
1. **上下文小于约 7 万的本地模型，示例书第一句就发不出去。** 真窗口量到：示例书「慢钟」发第一句时整个请求 54,285 字节（系统指令 2,934、工具 2,664，其余是书的固定上下文和对话）。M27 `context.rs` 按一字节一单位估算，再留 8192 输出余量和一成余量，所以上下文 40960（Ollama 报给 qwen3:14b 的值）时这一句在发出前就被判成太长，面板出现现成的「继续此任务」，服务一个对话请求都没收到；131072 时正常。问不到上下文时的 32768 兜底也一样。中文一字三字节，估算比真实 token 数大不少；改估算会影响四家，本路没动，等监管会话或作者定。作者可以在设置里手填更大的上下文，但 Ollama 实际开的大小比填的小时会悄悄丢内容。
   - **2026-11-16 改了（监管会话定，PT4／LM 小修，同日又调一次）**：M27 改成按字的种类估 token（中文和别的非 ASCII 字一字 1.5 个、英文四个字母一个、数字一位一个、标点两个一个，四家和本地同一套，任何时候不超过原来的字节数），输出余量没给时是上下文的八分之一、最多 8192（40960 留 5120，32768 留 4096），见 [m27-agent-runtime.md](m27-agent-runtime.md)「请求有多长」。同一句话现在估约 2.3 万个；上下文 40960 和问不到上下文时的 32768 兜底都能发出去（`dr-view-agent/tests/local_context.rs`，真的驱动对着本机假服务；32768 那档富余约 2 100 个）。131072 和 1M 上下文只会比原来少省略。还没有的：在线服务因为超出上下文拒掉请求时，`dr-agent-providers` 没有单独的一类错误，也不会省略后重发。
   - **2026-11-24 又改了（CX）**：11-19 给 Agent 加了任务计划和工作记忆四个工具（估约 1 700 个）以后，32768 那档只剩零到十几个，示例书第一句大约十次有一次发不出去（过不过看随机 id 里数字多少）。现在书的结构说明原样作为 JSON 放进钉住的那条记录（不再是装着 JSON 的字符串，少一层转义，估数少约 2 200 个），对话记录自己的 id 一字节算一个（同一个请求每次估得一样）；32768 剩 2 168、40960 剩 8 516，测试守住 32768 至少剩 1 024。对照本机缓存的 Qwen3 分词器：这个请求真实约 15 400 个，估数是它的 1.5 倍。拆开的数、余量是哪些提交吃掉的、为什么不会估少，见 [m27-agent-runtime.md](m27-agent-runtime.md)「小上下文下的余量」。
2. 真实 Ollama、LM Studio、llama.cpp 由作者自己验；自动测试只用合成的假服务。
3. **网上的服务一家真的都没连过**（CA）：中转站、聚合服务在工具调用、流式分块、用量字段上的差别，要到真连上才知道；自动测试只对着回环上的替身。
4. **网上的服务走系统代理**（NP 的规则，`dr_platform::proxy`）：本机和局域网直连，别的走系统代理；网上的自定义服务的清单和对话都走代理（`tests/system_proxy.rs` 用假代理守住：`api.example.com` 的两次请求都是 `CONNECT api.example.com:443`）。2026-12-02 已按作者决定统一为 `dr_platform::proxy::reach`，两边均将 `*.localhost` 归为本机（`dr-agent-providers` 单元测试覆盖 `ollama.localhost`、`API.LOCALHOST.` 与 `.localhost`）。
5. 网上的服务的对话和「测试连接」沿用本地的 5 分钟读超时（`local::MODEL_WAIT`，「测试连接」等候上限照旧），没另设。

## 先问作者同意（2026-12-25）

App Store 审核指南 5.1.2(i) 要求：个人数据交给第三方（点名包括第三方 AI）以前说清楚交给谁，并取得明确同意。指南没说作者自己填 Key 就不用问，所以四家和网上的自定义服务都问；本机和局域网的模型服务是作者自己的机器，不问。问的那张卡、设置里的那一行在 [M31](m31-agent-panel.md)「先问同意」。

**关口在最底下。** 带内容的请求全都从 `ProviderDriver` 发，`transport.rs` 的 `Consents::allow` 在每次发 HTTP 请求以前看一次（重试、换令牌重发、搜索降级、`pause_turn` 续接也各看一次），没同意就报 `ModelErrorCategory::Consent`，不建连接。标题、主页签到、看图、长任务续跑这些后台请求走的是同一个驱动，新加的调用者也绕不开。发送途中同意被撤回，请求当场断掉。

**唯一不看同意的是 `ProviderDriver::check`**：测试连接的那一句，内容写死是「Return exactly OK.」，调用者给的系统提示词、工具都不带。模型清单、登录、换令牌本来就不带作者的内容，不经过这里。

**按收件人记**（`dr_agent_providers::consent::Recipient`）：`openai-codex`、`openai`、`anthropic`、`deepseek` 各一个；网上的自定义服务按 `主机[:端口]`，两个服务指着同一处只问一次，改到别的地址要重新问。`ProviderDriver::new` 必须给 `Consents`，正式程序从空的开始，由界面照设备上记的填进去；`Consents::everyone()` 只在测试里有（`test-support`）。

**测试**：`tests/transport.rs` 的 `a_provider_the_author_has_not_agreed_to_gets_no_request`（四家、三种用途，假服务收到 0 个请求；同意一家只放行一家）、`consent_taken_back_ends_the_request_under_way`、`the_connection_check_needs_no_consent_and_carries_nothing`；`src/internet_tests.rs` 的 `a_service_on_the_internet_is_agreed_to_first`；`src/consent.rs` 的单元测试。从界面的每一处试在 `dr-view-agent/tests/consent.rs`。

## 连上以后用哪个模型（2026-12-27）

作者：「它们默认模型是怎么定的？能不能默认定最新的模型？」原来取的是随包清单里的第一个，厂商出了新的也不会用上。现在新连上一家、或者换到一家时，用它最新的那个（`catalog::newest`）：

| 哪一家 | 怎么算最新 |
| --- | --- |
| ChatGPT 订阅 | 服务端的清单带先后（`priority`），取第一个，官方客户端也是这样；没给先后的排在后面 |
| OpenAI | 模型名里版本号最高的，小的那几种（`luna`、`mini`、`nano`）不算；同号的按随包清单的先后 |
| Anthropic | 最新的 Sonnet；清单里没有就取第一个 |
| DeepSeek | 名字不随版本变，取第一个 |

- 随包清单先顶上；这一家自己的清单一到，若还是刚才顶上的那个，就换成清单里最新的（`Connections::begin_with_newest`）。只换这一次：以后厂商再出新的，不会自己换。
- 作者自己选过的，换提供方再换回来、重新读清单都不动。随包默认的那个算没选过。
- 选中的模型不在随包清单里时，这台设备把清单里对它的描述记下来（设备值 `agent.known_model`），重开以后不等清单也能用；清单取不到时它也留着。

测试：`dr-agent-providers/tests/auth_catalog.rs` 的 `a_connection_begins_with_the_newest_model`，`dr-view-agent/tests/connection.rs` 的 `a_provider_begins_with_the_newest_of_its_own_list`。

## 重新核对（2026-12-31）

作者：「你重新看看各大模型API的接入指南，接口。」对着各家当天的官方文档把四条路线和自定义服务逐项对了一遍。上面各节已经改成现在的样子，这里只记改了什么、为什么。

- **Claude 5.6 和 Fable 5.2 会拒绝「前文变过」的请求。** 它们的思考签名和前面的对话绑在一起；运行时放在对话前面的计划、记忆在同一轮里会变，变了就回 400。现在照官方的办法：被拒以后带上 `thinking-binding-controls-2026-08-01` 和 `block_binding: {"prefix_mismatch_behavior":"drop_block"}` 再问一次，作废的思考由服务端略掉；记在 `Replay.drop_thinking` 上，这一轮后面直接这样问。平时不发这个测试头，免得它退役时连累所有请求。
- **Claude**：拒答（`stop_reason: refusal`）和超长（`model_context_window_exceeded`）分得出来；`claude-sonnet-5` 选「不思考」时真的关掉。
- **OpenAI**：系统指令改放进 `input`，`phase`，内容过滤算拒答；没有思考的回答不再当成坏响应。
- **DeepSeek**：历史思考带回去、能看图的型号能看图、三种新的结束原因、缓存用量的两种写法。
- **错误**：多了 `TooLong`、`Refused`、`Region` 三类和界面上的说法。xAI、Gemini 用 400 报密钥错，也认成密钥无效。
- **随包清单**：Claude Sonnet 5.6、Opus 5.6、Fable 5.2，GPT-6.3 Astra、6.2 Sol、6.1 Terra、6 Luna；旧型号还认得。
- **自定义服务**：地址规则、把思考和签名带回去、清单字段，见上面「自定义服务」。

真模型只试了 DeepSeek（直连一遍，当自定义服务接一遍：调工具、拿结果、下一轮追问，都正常）。Claude、OpenAI、ChatGPT 订阅和别的自定义服务只对着本机假服务和官方文档，没用真账号试。

新测试：`tests/transport.rs` 的 `thinking_a_changed_history_made_invalid_is_left_out`；`tests/local.rs` 的 `thinking_goes_back_and_a_server_that_refuses_it_is_asked_without`、`a_service_at_its_own_path_is_asked_there`；`chat.rs`、`deepseek.rs`、`responses.rs`、`anthropic.rs`、`local.rs`、`error.rs` 各自的单元测试；`dr-agent/tests/runtime.rs` 的 `a_request_too_long_for_the_model_is_asked_again_with_less`。
