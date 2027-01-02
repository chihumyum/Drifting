# M35 账号与登录

交回状态：2026-11-09，M35 账号与登录已完成，待合入 `main`。

## 做了什么（大白话）

1. **没有配官方服务地址的构建默认纯本地运行**：启动、读书架、打开设置都不发任何网络请求，欢迎页账号步骤、用户菜单的登录项和「设置 → 账号」的云端登录区都不显示，侧栏和书架左下角永远显示「本地」。
2. **首次启动欢迎选择**：配了 Hosted 服务地址且设备尚未选择过时，在首次运行流程（`dr_view_sea::first_run`）的选 Markdown 文件夹之前先出欢迎卡片，提供「邮箱登录」和「先在本机使用」。选「先在本机使用」直接进入本地书库；选「邮箱登录」「用 Google 继续」或「通过 Apple 登录」（服务端有才显示，见下面「通过 Apple 登录」）在卡上面打开登录弹窗，登录成了才算答过，关掉弹窗还回到这张卡。
   - **同意条款只占一行**（2026-11-13，与 0.1 的 `ConsentLine` 一致）：欢迎卡最下面一行淡字「继续即视为同意相关条款」，不再整段写故障报告说明。这一行放在欢迎卡上，是因为选本地继续的人也会经过这一页，而官方版没登录也会发故障报告。「相关条款」带下划线、比周围的字深一档；指着它，或者按它（鼠标、Enter / 空格、读屏的「按下」都行），浮出 dr-ui 的悬停卡：卡里一句话是故障报告说明（`consentCard.crashReports`，按设置页自己的名字指路：「设置 → 本地数据 → 数据使用」），卡底两行「服务条款」「隐私政策」带外链记号，按了在系统浏览器里打开；构建没给服务条款链接时没有那一行。卡朝下展开，不盖住上面的继续方式。
   - 这一行只在欢迎卡上：登录弹窗不管从哪里打开（欢迎卡的「邮箱登录」、账户菜单、设置）都没有它。0.1 当天试过把它也放进登录流程，随即退回（`2e4ae6fbd`），新版照最后的定法。
   - 句子按 `{{terms}}` 占位拆成前后两段，中间放可悬停的词，九种语言占位位置各不相同（`auth.legal.consent`、`auth.legal.consentTerms`、`auth.legal.terms`、`auth.legal.privacy`）。
   - 链接在构建时给：`DRIFTING_TERMS_URL`（不给就没有服务条款那一行）、`DRIFTING_PRIVACY_URL`（不给就指仓库的 `PRIVACY.md`），对应 0.1 的 `VITE_TERMS_URL` / `VITE_PRIVACY_URL`。正式版的发布工作流（M42）要和 `DRIFTING_API_BASE_URL` 一起设成 `https://drifting.cc/terms`、`https://drifting.cc/privacy`。
3. **五种登录、注册与找回方式**：
   - **邮箱 + 密码登录**：未验证邮箱返回 `EMAIL_NOT_VERIFIED` 时直接跳到 6 位验证码核验页；
   - **邮箱注册 + 6 位验证码验证**：支持重发验证码及 30 秒倒计时；邮件配额用尽或投递失败时明确提示作者仍可先在本机写作（2026-12-17 才真的接上，之前一律说「请检查邮箱和密码」，见下面「出错时说什么」）；
   - **邮箱 6 位验证码直接登录**（免密）；
   - **忘记密码**：发 6 位验证码并用新密码重置；重置以后这个账号在所有设备上的登录都失效，要用新密码重新登录（服务端 2026-12-29 起）；
   - **Google OAuth 登录**：打开登录对话框时才问服务端 `GET /api/auth/providers`（2026-12-29；以前 App 一启动就问，没登录也联网），声明支持 `google` 时显示按钮；没问到以前照样能用邮箱登录。欢迎卡上的「用 Google 继续」一直在，点了才问：服务端没有 Google、或者问不到，就停在登录对话框里。登录时生成 256 位随机 `state` 与 PKCE S256 `challenge` 落盘到 `<数据目录>/native-oauth-state.json`（有效期 10 分钟），用系统浏览器打开 `/api/auth/oauth-redirect/google`，通过 `drifting://auth/callback`（或开发 scheme `drifting-next-dev://auth/callback`）收一次性 `code`，在后台向 `/api/auth/native-exchange` 换取会话令牌。即使弹窗关掉或应用冷启动收到深链也能完成登录。
   - **通过 Apple 登录**（2027-01-01）：和 Google 走同一条路，网址是 `/api/auth/oauth-redirect/apple`，见下面「通过 Apple 登录」。
4. **每个账号独立书库，本地书库永远保留**：
   - `<数据目录>/libraries.json` 维护本地书库（`id: "local"`，路径 `library/`）和各账号书库（`id: "account-<SHA-256(user.id)前16字节hex>"`，路径 `libraries/account-<hex>/`；登录时导入过 0.1 的账号改指导入的目录，见下文「登录状态下导入 0.1 的库」）；
   - 每次写完登记表，旁边留一份 `libraries.json.bak`（2026-12-28）：哪份书库是谁的只记在这里。登记表读不出或不见了，就用这一份放回去（读不出的那份改名 `libraries.json.unreadable-<毫秒>` 留着）；以前会从头写一份只有本机书库的，登录过的作者看到的是空书架；
   - 登录账号 A 切到 A 的书库，退出登录切回本地书库，换登账号 B 切到 B 的书库，各书库文件互不覆盖；
   - 内置示例书（《慢钟》等）在本地书库首次打开时写入；账号书库先空着等 M36 把云端项目拿下来，确认账号里从来没有过东西才写（[m24-sea.md](m24-sea.md)「账号书库里的样书」）；
   - 离线启动或会话令牌过期（401 `NeedsReauth`）时**不踢回本地书库**，继续打开上次的账号书库离线写作。会话从钥匙串里没了、或者读不出来（换电脑、从备份恢复、换了签名），也一样：记着的账号资料和登记表都说开着的是这个账号的书库，那就不是作者登出的（登出会把两样都收掉），照「登录已过期」请作者重新登录（2027-01-01；以前换成本机书库，账号里的书从书架上整个消失，一句话也没有）。这时照样问一次服务端账号还在不在；
   - 这台设备有会话、却从没问到过它是谁的（从 0.1 升级后第一次打开正好没网）：先开着本机书库，5 秒后再问，隔的时间翻倍、最长 60 秒，问到了就换成账号的书库（2026-12-28；以前要重开 App）。有书开着时先不问，免得写到一半换掉，回到「全部项目」再问。这段时间「设置 → 账号」不显示同步那一块；
   - 换了账号时，模型密钥、外部 Agent 连接、Markdown 文件夹还是上一个账号留下的，要先问（2026-12-29），见下面「换账号时留下的东西」；
5. **个人资料与改密**：在「设置 → 账号」里支持修改显示名（`1..=80` UTF-16 码元）、选择头像图片（JPG/PNG/WebP ≤ 5 MiB，自动居中裁成 256×256 并在 `#141210` 底色上合成为 ≤ 128 KiB 的 JPEG Data URL）或移除头像、修改密码（校验当前密码，新密码 ≥ 8 字节，成功后轮换本机令牌并使其他设备下线）。

## 出错时说什么、登录的最后一步、登出等上传（2026-12-17）

2026-12-17 作者定：这三处照 0.1 补上。

**出错时说什么**（0.1 的 `features/auth/auth-errors.ts` 和 `nativeOAuthErrorKey`）。登录对话框里每一种请求（密码登录、注册、发验证码、核验证码、找回密码、浏览器登录）失败时都经 `dialog.rs` 的 `map_auth_error`：

| 失败 | 说什么 |
| --- | --- |
| 服务端回 `MAIL_QUOTA_EXHAUSTED` | 「今天的验证邮件已经发完了。Drifting 不登录也能完整写作……」（0.1 原句） |
| 服务端回 `MAIL_DELIVERY_FAILED` | 「验证邮件暂时发不出去。……」（0.1 原句） |
| 连不上服务 | 「未能完成操作，请检查网络后重试。」（0.1 设置里账号出错的那句） |
| 429 太频繁 | 「尝试次数太多，请稍后再试。」（新写的一句，九种语言，见下） |
| 浏览器里取消了登录（`error=access_denied`） | 「已在浏览器中取消登录。」 |
| 邮箱已注册但没验证（`error=account_not_linked`） | 「这个邮箱已注册但还没验证，请先用邮箱登录并完成验证。」 |
| 浏览器登录等太久（`error=expired`、`state_mismatch`） | 「登录等待超时，请重新开始。」 |
| 打不开浏览器 | 「无法打开浏览器，请重试。」 |
| 邮箱或密码不对 | 照旧「请检查邮箱和密码」 |
| 验证码不对或过期 | 「验证失败」；找回密码那一步是「重置失败」 |
| 邮箱地址不对（服务端说的，或者要寄验证码时一看就不是邮箱） | 「邮箱地址不对，请检查一下。」 |
| 注册时填对了验证码，刚设的密码却不是这个账号的 | 这个邮箱早就注册过（注册时服务端故意不说）：回到登录，留着邮箱，「这个邮箱已经注册过，请直接登录。」 |
| 其余 | 服务端回包里的原话（`message`）；没有原话时按哪一步失败说「登录失败」「注册失败」「发送失败」「发送验证码失败」「验证失败」「重置失败」「登录没有完成」 |

- `dr-account` 认得两个邮件码（`AccountErrorCode::MailQuotaExhausted`、`MailDeliveryFailed`）；`AccountError` 多了 `server_message`，是回包里去掉首尾空白、不空的 `message`（或 `error`）。浏览器回来的 `drifting://auth/callback?error=…` 按上表分成 `OAuthCancelled`、`OAuthAccountNotLinked`、`OAuthStateExpired`，别的仍是 `InvalidOAuthCallback`。浏览器登录失败的回调由 `handle_oauth_deep_link` 记进 `Service`，开着的对话框不再等、说原因。
- 429 在 0.1 里显示服务端的原话（英文的「Too many requests」）；作者点了「太频繁」要有一句，0.1 没有现成的，所以新写了 `auth.errors.rateLimited`（`dr-i18n/own`）。「设置 → 账号」的改密码本来就按码说，也用上这一句。
- 和以前不一样：注册时邮箱已存在、名字不合规这几种，原来一律「请重试注册」，现在照 0.1 说服务端的原话。

**登录的最后一步**（0.1 登录流程的「正在同步书库」）。不管哪种方式登录成功，只要 App 里有同步监督（`dr_shell::sync::has_control`），对话框不关，换成「正在同步书库」「正在同步这个账号的项目，请保持应用打开。」；账号的书正在拉下来时下面一条进度和「已下载 x / y」（M36「第二台设备拉书的进度」）。登录以后完成一轮同步就自己关。一轮失败（这一轮停下来，而且在重试、离线、空间满、要重新登录或没能启动）就换成「同步没有完成」「暂时未能完成同步；正文已保存在本机，会自动重试。」，两个按钮：「稍后再说」关掉（后台照常重试），「重试」立刻再同步一轮、回到「正在同步书库」。右上角 ✕ 随时能关。这个账号的同步在这台设备上是暂停着的（见 [m36](m36-sync-v2.md)），就不等了，登录成功直接关上。和 0.1 不同：失败那句用的是设置里同一种状态的话，不用 0.1 的 `auth.sync.failedDetail`（它让人按「连接并同步」，新版没有这个按钮）；也不显示原始错误文字。

**第一次同步没做完就关了**（2027-01-01）。登录一个已有书的账号，书还没下来应用就被关掉，再打开时书架是空的；没网时以前一句话也没有，看上去像书没了。现在这个账号的内容在这台设备上从来没有读完过一次（`SyncRuntimeSnapshot::first_read_open`，没网打开也知道），又还没有下载进度可说时，书架最上面有一行：「这个账号的项目还没同步完，连上网后会接着同步。」「……会自动重试。」，正在问服务端时是「正在同步书库」。登录框里「同步没有完成」下面那一句这时也换成它，因为本机还没有正文。第一次同步完成后不再出现。

**登出等上传**（0.1 的 `SignOutDialog`）。还有改动没传上去时点登出，对话框问「直接退出 / 传完再退出」。按「传完再退出」对话框不关，写「正在把这台设备上的改动传上去，还剩 N 条。」，条数随同步往下走；传完自己登出、关上。中途两个按钮：「取消」不登出，同步接着跑（为登出停下的同步重新开始）；「不等了，直接退出」马上登出，没传的留在这台设备上，下次登录同一个账号接着传。正在登出时只剩一个灰掉的「退出中…」，关不掉。传到一半传不动了（断网、服务端不收），不登出，对话框回到开头那一问，写着还剩多少条。「设置 → 账号」里「断开同步」也走这一条：确认以后关上，在后台传，传完才断；5 秒还没传完、或者传不动，就弹出这个对话框问（2026-12-28：以前等 5 秒就登出，没传上去的一声不吭留在这台设备上）。

**代码**：`dr-account/src/profile.rs`（两个邮件码）、`oauth.rs`（回调里的 `error=`）、`client.rs`（`server_message`）、`fake_server.rs`（`fail_route`：让某条路回指定的状态、码和原话）；`dr-view-account/src/dialog.rs`（`map_auth_error`、最后一步）、`lib.rs`（`SignOutDialog` 三个阶段、浏览器登录失败记进 `Service`）、`settings_view.rs`（改密码的 429）。

**测试**：`dr-account` 的 `mail_rate_limit_and_browser_refusals_arrive_as_their_own_codes`；`dr-view-account` 的 `dialog::tests::the_dialog_says_why_a_code_was_not_sent`、`a_browser_sign_in_turned_down_says_so`、`signing_in_waits_for_the_first_sync_and_offers_a_retry`，`tests::sign_out_waits_in_the_dialog_counting_down_and_can_stop_waiting`、`tests::an_upload_that_does_not_finish_asks_again`；`dr-sync/tests/schedule.rs` 的 `signing_out_after_the_upload_waits_for_all_of_it`。都对着本机假服务和 GPUI 测试平台。

## Google 登录和服务端的协议对齐（2026-12-25）

协议是服务仓库的 `docs/native-oauth-v1.md`。在这以前客户端有四处对不上，真用会登录失败，而本机假服务照着客户端的写法答，所以测试一直是绿的：

| 哪一步 | 以前 | 现在（协议） |
| --- | --- | --- |
| `GET /api/auth/providers` | 认 `{ "google": true }`，真服务不这么答，所以按钮从不出现 | 认 `{ "providers": [{ "id": "google" }] }` |
| 浏览器打开的网址 | `/api/auth/native-start?provider=google&…` | `/api/auth/oauth-redirect/google?…` |
| `POST /api/auth/native-exchange` | 只带 `code`、`codeVerifier` | 还带 `redirectUri` |
| 换回来的东西 | 当作有 `user` | 只有 `token`，拿它再问一次 `get-session` 才知道是谁 |

- 换令牌被拒（`INVALID_GRANT`：码用过了、过了两分钟、对不上）说「登录等待超时，请重新开始。」
- 对话框里点「取消」以后，浏览器迟到的回调不再把人登进去（0.1 就是这样）；重新点一次 Google，也不会先冒出上一次留下的报错。
- `dr-account/src/fake_server.rs` 现在和真服务一样严：网址、`nativeState`、`codeChallenge`、`redirectUri` 不合规就直接失败，换令牌只回 `token`。

**测试**：`a_provider_is_offered_when_the_service_names_it`、`browser_sign_in_live_and_cold_start_and_replay_protection`（加了取消以后迟到的回调；Google、Apple 各走一遍）。`dr-account/tests/real_server.rs` 对着一个真的服务走（平时忽略，跑法在文件开头）：Google 登录（服务自带的模拟 Google）、拿别处的码来换被拒、注册到注销并由另一台设备发现。

## 通过 Apple 登录（2027-01-01）

App Store 要求：有 Google 登录，就要有一个同等的、能隐藏邮箱的登录。按钮、网页、回到应用这一整条路和 Google 是同一条，桌面、iPhone、安卓是同一份代码。0.1 不加：它不认识的登录方式本来就不显示。

**按钮什么时候在。** 只看服务端：`GET /api/auth/providers` 里有 `apple` 才显示，没有就和从前一模一样；客户端不认识的名字一律当没看见。登录对话框打开时照旧问一次。欢迎卡多问一次：Google 在卡上一直在（点了才问），Apple 不能这样，服务端还没开通时点开是死路，所以**第一次启动、欢迎卡做出来的时候问一次服务端有哪些登录方式**，问到有 Apple 才把它加上。应用名在字海上停的那一秒多里通常就问到了。这一次请求不带任何身份，只在配了服务地址、又没答过欢迎卡的设备上发；答过以后，没登录的启动还是一个请求都不发。

**按钮长什么样。** 两个浏览器登录用同一种按钮（`Button::way_in`）：等高、等宽、同一种圆角和字，谁也不比谁显眼，也都不是主按钮。Apple 对自己的按钮有规定（logo 只能用官方的、和字同为纯黑或纯白、logo 高度等于按钮高度，浅色底上白按钮要带描边，不能比别家的小），这个样子两边都合适：浅色主题白底黑字加一条细线，深色主题白底黑字。文案是 Apple 自己各语言的说法（`auth.social.signInWithApple`），中文用作者定的「通过 Apple 登录」。logo 的来历见仓库根目录的 `ASSET_PROVENANCE.md`。等浏览器时，点的那个按钮写「等待浏览器授权…」、旁边是「取消」，另一个先按不动。

**同一个账号。** 认人用的是 Apple 给的编号，同一个开发者团队下的应用和网页看到的是同一个，所以手机上用 Apple 注册的人，在电脑上、安卓上用 Apple 登录进的是同一个账号，选了「隐藏邮件地址」也一样。同一个邮箱已经用密码或 Google 注册过时，规则和 Google 一样，由服务端决定（服务仓库的 `docs/native-oauth-v1.md`）。隐藏的邮箱就是账号的邮箱，验证码、注销码都寄到那里，Apple 转给本人。只有第一次登录 Apple 才给名字，没给的话显示邮箱前半截，可以在「设置 → 账号」里改。

**注销。** 客户端没有变化；服务端删账号时去 Apple 那边撤销授权，撤不掉不拦注销，之后再试。

**没用系统自带的那块登录面板。** iPhone 上先用和 Google 一样的小窗（`ASWebAuthenticationSession`）。原生面板少一次输密码，但要正式的 bundle id、描述文件里的权限和真机真账号才能做和验；以后要加，编号是同一个，进的还是同一个账号。

**代码**：`dr-account` 的 `OAuthProvider`、`AuthProviders`、`AccountService::start_oauth`；`dr-view-account` 的 `ways_in`、`way_in`、`welcome_ways_in`、`dialog.rs`、`dialog/phone.rs`；`dr-ui` 的 `Button::way_in`、`assets::Brand`。`dr-platform` 的 `web_sign_in.rs` 和两个手机应用没有改。

**测试**：`dr-account` 的 `a_provider_is_offered_when_the_service_names_it`、`browser_sign_in_live_and_cold_start_and_replay_protection`；`dr-view-account` 的 `the_welcome_shows_apple_once_the_service_names_it`（桌面和手机，服务端给不同的名单）、`signed_out_nothing_is_sent_until_the_sign_in_opens`、`dialog::tests::a_browser_sign_in_turned_down_says_so`、`a_browser_sign_in_goes_through_the_apps_own_window`、`dialog::phone_tests`。`dr-account/tests/real_server.rs` 的 `apple_signs_in_through_the_browser`、`a_hidden_address_is_one_account_on_every_device` 对着一个真的服务走，服务自带模拟的 Apple。

**真窗口看过的**（2027-01-01，本机服务加它自带的模拟 Apple）：桌面版浅色、深色、英文的欢迎卡和登录对话框；等待、取消、用隐藏的邮箱注册、关掉再开还登着、「设置 → 账号」里的样子。iPhone 模拟器浅色、深色的欢迎卡；小窗里取消；用电脑上刚注册的那个人登录，进的是同一个账号，名字没有被改。安卓模拟器（安卓 15，Chrome）：欢迎卡和登录页都有这个按钮；应用里取消、网页上取消；用隐藏的邮箱注册，自己跳回应用并登好，书架上有两本样书；退出再登，停在浏览器里时应用被结束也照样登好，还是同一个账号。

**正式服务上的**（2027-01-01）：作者在 iPhone 模拟器里用真的 Apple 账号、选了隐藏邮件地址登录过一次，能进。安卓的 Chrome 里只打开过 Apple 自己的登录页，没有登录。

**没验的**：真的 Apple 账号在安卓、Windows 和桌面正式版上登录；iPhone 真机；用真账号注销，看 Apple 那边的授权有没有跟着没；经 Apple 转发的邮件到没到。开发版在 Mac 上走不完最后一步：登录完的网页要交给 `drifting:` 的默认应用，装着正式版的电脑上就是它，回到应用那一步由测试覆盖。

## 跟着系统代理走（NP，2026-11-24）

账号的客户端（`HostedClient`：登录、注册、会话、资料、Google 换令牌）和同步一样加了 `dr_platform::proxy::system()`：走系统设的代理，开发用的本机服务直连。见 [F7「第六轮」](../foundations/f7-platform.md#第六轮联网跟着系统代理走np2026-11-24)，回归 `dr-account/tests/system_proxy.rs`。系统浏览器里的 Google 登录页本来就跟着系统代理。

## 登录状态下导入 0.1 的库（2026-11-20）

登录时在「导入 Drifting 0.1」里导进来的书，进的是这个账号自己的书库（流程和规则在 [m10「登录状态下导入」](m10-import.md#登录状态下导入2026-11-20)）。账号这边改了三处：

1. **账号的书库可以换一次目录。** 导入先写进数据目录里一个新的 `reimport-v5-<uuid>/`，导完以后 `LibraryRegistry::adopt_for_account` 把 `libraries.json` 里这个账号那一行改指它：id 还是 `account-<SHA-256(user.id) 前 16 字节 hex>`，owner 还是 `Account { subject }`，只有 `path` 变。所以账号书库不一定在 `libraries/account-<hex>/` 了，以登记表为准；原来那个空目录留在磁盘上，不再登记。只能改当前打开着的那个账号、只能从它现在的目录改、只能改到数据目录里一个已经存在而且没登记过的子目录。改了以后退出再登录（`activate_account` 按 id 找到这一行）、冷启动（`settle_for_startup`）都打开新目录。
2. **`libraries.json` 的读改写加了一把进程内的锁**（`registry_lock`）。登录、退出、启动时的换库和导入的改指都先拿锁再读、改、存，免得后台刷新会话时用旧的内容把导入刚写的改指盖掉。
3. **`AccountService::reload_active_library`**：重读登记表，当前打开的是这个已登录用户的账号书库时，把状态里的 `active_library_dir` 换成登记表里的目录。界面这边是 `dr_view_account::follow_library_registry`：导入换库成功后调它，账号栏、「设置 → 账号」和同步监督就都认新目录；不启动偏好同步，也不再换一次库。

「每个账号独立书库」「登录不带入本机书库的书」不变：没登录时导入的照旧是新的本机书库（`Local`），和账号无关。

测试：`dr-account` 的 `an_account_library_moves_once_to_an_imported_directory_and_keeps_it`；整条路在 `dr-view-import/tests/account.rs`。

## 运营公告（2026-11-21）

0.1 从 `0.1.0-alpha.12` 起在通知中心显示 Drifting 服务的运营公告（account notices v1）：运营方发的维护时间、事故说明、对某位作者反馈的答复。切换以后运营方要靠它找到作者，所以新版照 0.1 接上了。契约以 0.1 的客户端和它的文档为准（[`docs/hosted-sync/notices.md`](../../hosted-sync/notices.md)、`src/renderer/features/notices/`），没有看也没有假设私有服务端的代码。

**协议。**

- `GET /api/account/v1/notices`，带账号的 Bearer 会话：回当前给这个账号的公告（旧的在前）、账号的已读线 `readThrough` 和 `refreshAfterSeconds`。每条有 `id`、`seq`（服务端每发一条加一，已读线就按它算）、`personal`（只给这一个账号）、`content`（`zh`、`en` 各一份 `title`、`body`）、`link`、`publishedAt`、`expiresAt`。
- `POST /api/account/v1/notices/read`，`{ "through": <seq> }`：把已读线抬到这里，回 `{ "readThrough": <seq> }`。服务端不往回挪，也不超过它发过的最新一条。
- 回 404 是服务端还没有这两条路（旧服务），不算错。除了已读线，什么都不告诉服务端；作者删掉了哪几条只记在本机。

**什么时候读（和 0.1 一样）。** 只在配了 Hosted 服务的构建里装上；账号「已连接」或「离线」时才读，没登录不读，本地版一个请求都不发。会话确认以后读一次（启动时、登录后、账号状态每次变化时）；窗口回到前台时读一次（离上次至少 15 秒）；之后窗口在前台时每隔 `refreshAfterSeconds` 读一次（默认 60 秒，夹在 15 秒到 1 小时之间），在后台时慢五倍、最多一小时。每 15 秒看一次到没到时候，所以公告一般一分钟内到；没有推送，App 没开就收不到。读失败按 1、2、4……最多 300 秒退避重试（随机抖动），不打扰作者；回 404 一小时后再问；会话被拒（401/403）五分钟后、或账号状态下次变化时再问，会话过期由账号状态去报。

**显示。**

- 每条公告是通知中心的一行。给所有账号的，来源写「公告」；只给这个账号的，写「消息」（0.1 的 `notifications.notice.personal`，经 `keys.txt` 原样从 0.1 的语言文件拷过来，九种语言都是 0.1 的原文，没有新文案）。
- 这一行的字是标题，下面几行是正文（保留正文的换行）。按界面语言选：中文界面（简体、繁体）用中文，其他界面用英文；只写了一种语言就用那一种。
- 只当纯文本：不解析任何标记，去掉控制字符和双向覆盖字符；标题是一行、最多 200 字，正文最多 2000 字，超出的截断、以「…」结尾；一次最多留最新的 20 条（通知中心总共留 50 条）；回包超过 1 MiB 整个不要。缺 `id`、`seq` 或没有字的条目丢掉，不显示半条；整个回包不对，就当这次读失败，列表和会话都不动。
- 时间用发布时间，比本机时间晚的按现在算。
- 日志和错误只写失败的种类和状态码，不写公告的字，也不写会话令牌。

**已读。**

- 通知中心的列表只在内存里。重启后服务端还在给的公告重新列出来，在账号已读线以下的进来就是已读。
- 通知中心打开时列着的，算这台设备读过；开着的时候进来的，关上时算读过。这一条对通知中心的所有来源都适用（和 0.1 的 `setCenterOpen` 一样）：外壳在通知中心打开和关上时都调 `Notifications::mark_read`（`dr_shell::workspace` 里的 `observe_self`，Esc、点外面、开设置或对话框盖上去，都算关上）。
- 读过的最新一条，或作者删掉的一条，把账号的已读线抬上去；账号的其他设备下次读时就当已读。一次只有一个已读请求在路上，失败了下次读的时候再发。
- 作者删掉的一条（行上的 ×，或「清空」）在这台设备上不再出现，直到服务端不再给它（设备记忆 `account.notices_dismissed`，按账号分开）。
- 运营方撤回的、过期的，下次读时从列表里拿掉，不当作作者删的。退出登录把这个账号的公告全拿掉；换一个账号，各看各的。

**和 0.1 不一样的地方。** 都是新版通知中心本来就没有的东西，按「不加界面」做了最接近的：

1. **带链接的公告不打开链接。** 0.1 点这一行用系统浏览器打开它的 `https:` 链接；新版通知中心的行只能打开书里的东西，不能开外部链接，所以链接只按 0.1 的规则解析（`AccountNotice::link`），不打开，这一行点了没反应。
2. **风铃上没有未读记号。** 0.1 有没读的公告时风铃换成名章；新版风铃本来就不显示未读（只在有同步问题时显示危险记号）。所以「读过」在新版里只影响账号的已读线，和重启后进来是不是已读，作者在界面上看不出来。
3. **别的设备读过的，这一行不变。** 0.1 把这一行单独标成已读；新版通知中心只有一个整体的「有没有未读」、没有每行各自的已读，所以只记下它读过、不再为它发已读请求。因为第 2 条，看不出区别。
4. **标题和正文在同一段字里**，标题在第一行（新版每行只有一段字）。
5. **「回到网络」不单独监听。** 0.1 听浏览器的 `online` 事件；新版没有这个事件。离线时照样按退避重试，账号状态从离线变回已连接时（`apply_account_state`）立刻读一次。

**代码。**

- `next/crates/dr-account/src/notices.rs`：解析和约束（`parse_account_notices`、`notice_link`、长度和条数上限）、`AccountService::read_notices` / `mark_notices_read`（没配服务、没会话时不发请求）。`client.rs` 的 `HostedClient::get_notices` / `mark_notices_read`：限着大小读回包，失败只带状态码。
- `next/crates/dr-account/src/fake_server.rs`：假服务的两条公告路由，照上面的契约（只给本账号的、已读线只升不降），测试用 `publish_notice`、`withdraw_notice`、`notice_read_through`、`set_notices_supported`（404）、`set_notices_failure`（如 500）、`set_notices_body`（原样回一段坏的或超大的字节）和 `requests_to`（某条路收到几次请求）。
- `next/crates/dr-view-account/src/notices.rs`：什么时候读、放进通知中心、已读线、删掉的记在本机；`init` 在配了服务时装上，`apply_account_state` 末尾告诉它账号变了。
- `next/crates/dr-shell/src/notifications.rs`：`Source::PersonalNotice`；`workspace/mod.rs`：通知中心关上时也读。

**测试。**

- `dr-account` 的 `notices::tests`（5 条）：只留格式对的条目、按 `seq` 排、同一个 id 只留一条、最多 20 条、刷新间隔夹住；纯文本清理和截断；链接规则；按界面语言选；坏回包的错误里没有回包的字。
- `dr-account` 的 `account_notices_are_read_for_the_signed_in_account_and_the_mark_only_rises`：本地版和没登录不发请求；只给一个账号的别的账号看不到；已读线只升不降、不超过最新一条；坏的、超大的、500 的回包报错，错误里没有回包的字；404 是 `Unsupported`；会话过期是 401 的 `Unauthorized`。
- `dr-view-account/tests/notices.rs`（7 条）：本地版一个请求都不发；没登录不读；登录后每条只列一次（后台每五分钟读一次，读几次都一样）、来源「公告」「消息」、按中文界面显示、打开通知中心才抬已读线；新来的不读不抬；撤回的下次读时拿掉、不算删掉；退出登录全拿掉、不再读；开着时进来的、关上以后才抬到它；重启后服务端还在给的重新列出来、已读的进来是已读、只列一次，删掉的不回来，删掉也算看过；坏的、超大的、500 的回包列表和会话都不动，失败后自己重试，服务好了就显示新的；404 一小时内不再问，401 五分钟内不再问，列着的不动。
- `dr-shell/tests/notifications.rs`：通知中心打开时读列着的，开着时进来的关上（Esc、开设置）时读，关着时进来的等下次打开。

**没验的。** 真实的 Hosted 服务（2026-11-20 从外面旁证过正式服务上公告接口在，没登录回 401；没有用真账号走过一遍）。真窗口里没看过这一行：现在没有通知中心的真窗口场景，F6 的离屏截图例子 `shell-capture` 在切到现行格式时删了，所以没有可以加公告的截图。窗口回到前台时读只在代码里：测试平台没有在前台的窗口，测试走的都是后台的间隔。

## 换账号时留下的东西（2026-12-29）

书按账号分开，可这三样是跟着设备走的：模型密钥（连同订阅登录和自定义服务）、外部 Agent 的连接、Markdown 文件夹。在同一台设备上从甲换成乙登录，它们还是甲的。

- **问什么**：登录成功以后，这台设备上一次登录的不是这个账号，而这三样至少还有一样，就出一个对话框：「上一个账号在这台设备上留下了：」，下面逐样列出还在的，没有的不列。两个按钮：「继续使用」「全部移除」。没有 ✕，Esc 也关不掉；关掉 App 不算答过，下次打开再问。
- **「全部移除」**：删掉密钥、断开连接、解除文件夹，和在设置里各自断开走同一条路。**文件夹里的文件一个都不删。** 有一样没移除成，对话框不关，说「没能全部移除，请再试一次。」，还在的仍然列着。
- **没答以前**：Agent 不用那些密钥发请求（在驱动出门那一关拦下），Markdown 文件夹不往里写这个账号的书、也不读进来，外部 Agent 连得上但看不到这个账号的书（和没开书一样）。
- **不问的时候**：同一个账号退出再登录；全新的设备；没登录时自己填的密钥，再登录第一个账号；换了账号但三样都不在。没登录时什么都不拦。
- 记在这台设备的设置里（`device.modules` 的 `account.device_owner`，只有账号 id）。

**代码**：`dr-shell/src/left_over.rs`（一个小登记处：每样东西登记「还在不在」「怎么移除」，以及现在拦不拦）、`dr-view-account/src/left_over.rs`（什么时候问、对话框）；密钥在 `dr-agent-providers` 的 `transport.rs`、`dr-view-agent/src/connection.rs`，外部连接在 `dr-view-agent/src/mcp.rs`，文件夹在 `dr-shell/src/mirror.rs`。

**测试**：`dr-view-account/src/left_over/tests.rs`；`dr-agent-providers` 的 `while_held_nothing_leaves_for_anybody`；`dr-view-agent/tests/consent.rs` 的 `what_another_account_left_sends_nothing_and_can_be_removed`（本机假服务数请求）、`tests/mcp_lifecycle.rs` 的 `another_accounts_connections_see_no_book_until_the_answer`；`dr-shell/src/mirror/tests.rs` 的 `another_accounts_folder_waits_and_keeps_its_files`。

## 已分享的链接（2026-12-29）

0.1 能把一章分享成网页，新版不能新建，可是以前分享出去的还开着。所以「设置 → 账号」里多一行「已分享的链接」：能看、能停，不能新建、更新、评论。

- 只在服务端说这个账号还有分享时出现；没有、问不到、服务端没有这个功能，都没有这一行。打开「设置 → 账号」、连着账号时问一次。
- 点开列出每条的标题和它所属的项目（按 0.1 的项目 id 在这个书库里找名字，导入保留这个 id；找不到写「不在这台设备上的项目」），后面「打开」（用系统浏览器）和「停止分享」。
- 「停止分享」先问一句：链接会失效，停止后不能恢复。服务端答「已删除」（或者它本来就没有了）才从列表里去掉；断网、报错就留着，写「操作没有完成，请检查网络后重试。」，登录过期写要重新登录。
- 接口是 0.1 用的那两条：`GET /api/share/v1/shares`、`DELETE /api/share/v1/shares/{id}`。网页地址是服务源加 `/s/<token>`。

**代码**：`dr-account/src/shares.rs`、`dr-view-account/src/shares.rs`、`settings_view.rs`（电脑）、`settings_view/phone.rs`（手机）。**测试**：`links_are_listed_and_stopped`、`what_0_1_shared_can_be_stopped`、`what_0_1_shared_can_be_stopped_on_a_phone`、`without_links_there_is_no_line`。

## 注销账号（2026-12-25）

作者在 App 里自己注销账号：往账号邮箱寄一个只用来注销的 6 位验证码，填对了服务端当场删掉这个账号的全部数据。**本机的书一本都不动。** 协议以服务端的 `docs/account-deletion-v1.md` 为准。

**协议。**

- `POST /api/account/v1/deletion/code`（带会话，没有正文）：寄验证码，十分钟有效，能猜五次。
- `POST /api/account/v1/deletion`（带会话，`{ "code": "012345" }`）：注销，回 `{ "deleted": true }`。这一个请求最多等 60 秒，别的还是 10 秒。
- `POST /api/account/v1/deletion/status`（不带会话，`{ "userId": "…" }`）：这个账号 id 是不是注销了的。会话被拒（401）时用来分清「登录过期」和「账号没了」。
- 前两条回 404 是服务端还没有注销（`AccountErrorCode::DeletionUnsupported`），不当成已经注销。只有服务端明白回答 `deleted: true` 才算注销；问不到、答不清都还是「需要重新登录」。
- 注销的回答在路上丢了（断网、5xx），或者再按一次得到 401，先问 status 再决定报不报错。

**账号的书库就地变成本机书库。** 账号没了以后，`LibraryRegistry::close_account` 改一次 `libraries.json`：

- 本机那一行（`Local`）的 `path` 改指账号书库的目录，账号那一行去掉，`activeId` 指本机。打开着的书库目录没有变，所以不用换库，开着的书页照旧。
- 原来的本机书库记进 `settling.moveIn`（里面的书等着搬进来），账号书库记进 `settling.forget`（等着清掉它对云端的记忆）。目录都留在磁盘上，不删。
- 账号的书库 id 记进 `closedAccounts`。

这是唯一的转折点，一次原子写（先落盘再改名）：写之前一切照旧，会话还在，下次启动会再问一遍服务端；写之后书就在本机书库里。然后才清会话令牌、资料缓存和没完成的浏览器登录。停在这两步之间，下次启动 `AccountService::new` 看见这个账号在 `closedAccounts` 里，就当没登录、把令牌清掉。写不进去（磁盘满）时会话留着、报错，再按一次或下次启动接着做。

**别的设备。** 启动时会话被拒（`bootstrap`）、运行时同步被拒（`AccountService::session_refused`）都会问 status；注销了就按上面同样的办法接管，并在 `libraries.json` 里记 `tellClosed`，等着告诉作者。作者自己正在注销时，别的请求收到的 401 等那次注销有了结果再说，不当成别处注销的。

**在这台设备上早就登出的账号。** 它的书库一动不动：登记和目录原样留着，不搬、不删、也不显示。只有当时打开着的账号书库会变成本机书库。不同账号的数据在一台设备上必须分开，登出以后这个账号的书只有它自己再登录才看得见；别的人在这台 Mac 上登录，不能因为它在别处注销了就看到它的书。别的账号登录时也不去问它还在不在。同一个邮箱重新注册是新账号、新 id、新书库。

**注销了又活过来的账号**（服务端恢复了备份之类）能登录时，给它一个新目录（`libraries/account-<hex>-2`），不会和已经变成本机书库的旧目录指到一处。

**接管以后要收拾的。** `libraries.json` 的 `settling` 里记着的两件事，由 `next/crates/dr-app/src/take_over.rs` 在后台做，条件是打开着的正是本机书库、同步已经放手（`reconcile` 配成没登录之后才开始）：

1. **忘掉云端**（`dr_sync::forget_account`）：清掉这个书库里同步记下的一切（流、游标、对过的账、放一边的记录、失败次数）。这些只对原来那个账号的云端有意义，留着会让以后的同步以为早就传过。
2. **把原来本机书库的书搬进来**（`dr_export::book_file::copy_book`，和导出再导入同一套代码，不经过文件，没有 1 GiB 上限）：书架上和最近删除里的每一本，连对话、历史和素材；作者的项目模板、模块、技能也带过来。书和它里面的条目、素材、对话的 id 在这个书库里都没人用过（也没永久删过）就全都不变，只记在这台设备上的东西也跟着来（2026-12-28 只有书的 id 不变，2027-01-01 起全部；`dr-store` 的 `carry_book`）：Markdown 文件夹接着用原来那一份、搬家途中在外面改的字照样进来（以前在旁边另起一份「书名 2」，原来那份再也没人读），对话改过的名字、对话里发过的图片、历史里留下的点、开着的标签也都在。有一个 id 被占了就全部换新 id，两个书库里有同一本书也不会撞上，这时只记在本机的那些不带。作者没动过的内置示例书不搬；以前格式的书和编辑模板用的工作区不搬，它们本来就不在书架上。

搬一本书之前先记下「正在搬哪本、搬成哪个 id」，搬完再记「搬好了」。停在任何地方，下次启动先看那个 id：书完整就算搬好，不完整就把已经写进来的清掉重来（`book_file::settle_copy`；书目那篇文档最后写，写齐了才算完整）。**原来的书库只读不改，目录一直留着。** 哪本搬不动，别的照搬，这一本留在账上、下次启动再试，并在铃铛里说原来的书库在哪儿（电脑上可以打开那个文件夹）。换库、退出时搬完手上这一本就停。

登进别的账号以后打开着的不是本机书库，就不动；回到本机书库再接着做。

从 0.1 导入时，原来的本机书库也记进 `settling.moveIn`，搬法一样（2026-12-28，[m10](m10-import.md#本机原来的书和重复导入2026-12-28)）。

**界面。** `dr-view-account/src/deletion.rs`。

- 电脑上在「设置 → 账号」最下面，手机上在账号页最后一行：「注销账号…」，普通颜色。只有账号连着的时候才有；没登录、离线（登录以后网断了也算，看同步的状态）、要重新登录时没有。
- 点开先说清楚：删什么、不能恢复、服务器备份最多再留 40 天、这台设备上的项目留在本机；有没传上去的改动就说一句它们也留在本机（不必先传完）；云端可能还有没下载到这台设备的内容（第一次同步没完、有这台设备读不懂的内容、同步停着或连不上）也说一句，那些注销后就没有了。然后「发送验证码」→ 填 6 位 →「注销账号」→「账号已注销」。电脑上是一个对话框，手机上是一页。
- 按下「注销账号」以后不能取消；窗口关了，回答来了照样接管。电脑上打开着时键盘归它，Esc 就是取消（注销完是关闭）。
- 服务端没有这条路、发不出信、正忙：「暂时不能注销，请稍后再试。」
- 在别的设备上注销的：铃铛里一条「账号已注销。这台设备上的项目都还在，只存在本机。」看过或移除之前，每次启动都再说一遍。

**测试。** `dr-app/src/take_over/tests.rs` 用磁盘上的真书库（合成的书）：反复杀掉正在搬书的进程，直到搬完，每本书正好一份、账号的书每次都打得开；停在一本书的头一个字节之前、中间、最后一个字节之后；一本坏书不挡别的；原来的书库打不开；中途登进别的账号；连着注销两次，三个书库的书到一处；整个 App 跑着时账号在别处注销、马上又换库。`dr-sync/tests/forget_account.rs`、`dr-export/tests/copy_book.rs`、`dr-view-account/src/deletion/tests.rs`（电脑和手机各走一遍）。

`dr-account` 的测试在 `dr-account/src/deletion.rs`：真书库、本机假服务。验证码错、过期、猜满五次；回答丢了；服务端没有这条路；会话过期不当注销；登记表写不进去再来；停在清会话之前；连着注销两次；登出过的账号在别处注销，换个人登录，它的书库原样不动；注销时别的请求撞上 401。

## 对着真服务端走一遍（2026-12-25）

服务端是服务仓库的本机容器（PostgreSQL、对象存储、Mailpit），账号和书都是合成的。走过：注册、邮箱密码登录、浏览器登录（服务端用 Google 的替身，`DRIFTING_OAUTH_MOCK=1`）、两台设备、公告到达并在每台上标为已读、注销、登录着导入 0.1 的账号书库。两台同时导入同一个 0.1 账号库时服务端只收一台的，另一台说「这个账号已经有书了，直接同步就行。」，同步以后书一样。

照这一遍改的：

- **注册后自己要验证码。** 真服务端注册时不寄码，要客户端再要一次；假服务照着改了。寄的时候对话框写「正在向 … 发送验证码…」（`auth.verify.sending`，九种语言）。
- **新密码至少 10 位**（`MIN_NEW_PASSWORD_LENGTH`），注册、重设、设置里改密码一个数（作者 2026-12-26 定；0.1 的设置里和服务端本身是 8 位起）。写「10–128 个字符」的两句是新写的（`auth.newPassword`，九种语言）。
- **启动时示例书只写进打开着的本机书库**（`seed_local_samples`；账号的书库要等第一次同步，由 `seed_account_samples` 写）。开发版重启会丢登录，以前先照登记打开账号的书库，随后发现凭证没了才换回本机，在这中间写示例书会写进账号的书库、跟着传上去；现在留在账号的书库里请作者重新登录。
- **表单**：打开时光标在第一格；Tab、⇧Tab 在各格之间走（`dr_ui` 的 `tab_through`，反馈、导出、Agent 的几张表单、查找替换、项目模板一起接上；手机版没有接）。

`dr-account/tests/real_server.rs` 平时跳过，要跑时起一套服务端的本机容器：

```bash
DR_ACCOUNT_REAL_SERVER=http://localhost:<端口> \
DR_ACCOUNT_REAL_MAIL=http://localhost:<Mailpit 端口> \
DR_ACCOUNT_REAL_SQL="docker exec -i <postgres 容器> psql -U drifting -d drifting_hosted -XAtq -v ON_ERROR_STOP=1" \
cargo test -p dr-account --test real_server -- --ignored
```

没走过的：线上的服务、真的 Google 账号、免密登录和找回密码、系统钥匙串、Windows。

## 定下的事

- **分层**：协议、状态机、OAuth PKCE、书库注册表与本机假服务全部放在服务层 crate `next/crates/dr-account`（`Layer::Services`，不依赖 GPUI）；界面弹窗、首次运行步骤、设置页与书库切换挂接放在界面层 crate `next/crates/dr-view-account`（`Layer::Interface`）。
- **凭据按服务源隔离**：会话令牌通过 `dr_platform::SecretStore` 存在 `dr_platform::secrets::keys::hosted_session(origin)` 下；`<数据目录>/hosted-profile.json` 只存脱敏的展示资料（显示名、邮箱、头像 Data URL、服务源），绝不存令牌。
- **并发请求防覆盖**：`SessionTokenStore` 维护单调递增的会话代数（`revision`），后台 `get-session` 刷新若跨越了用户的登录、退出或改密，旧请求返回时通过 `capture_if_revision` 自动丢弃，不会把已退出的会话写回。
- **深链兼容**：OAuth 回调统一走 `drifting://auth/callback`，`dr_platform::DeepLinks` 对 `auth/` 路径同时接受构建自身的 scheme（如 `drifting-next-dev`）和正式的 `drifting`，而 `open/` 仍严格只认构建自身的 scheme，避免开发版与正式版互相抢书。iPhone 例外：登录走系统的登录小窗，回调直接交给开它的应用，不经过系统的链接登记，见 [phone-ios.md「用浏览器登录」](../phone-ios.md#用浏览器登录)。

## 接口

```rust
// 服务层（dr-account）：
let config = dr_account::HostedConfig::for_build(&identity);
let svc = dr_account::AccountService::new(config, data_dir, identity.url_scheme, secrets)?;
let state = svc.bootstrap(); // 启动时后台校验 get-session；没登录就一个请求都不发
let providers = svc.ask_providers(); // 打开登录对话框时才问

// 界面层（dr-view-account）：
dr_view_account::init(dr_view_account::Service::for_build(&identity, data_dir), cx);
dr_view_account::open_auth_dialog(window, cx);
dr_view_account::sign_out(cx);
dr_view_account::apply_account_state(state, cx);
```

## 外壳里的挂接点

1. `next/crates/dr-app/src/library.rs`：`open_active` 在启动打开书库前读取 `<数据目录>/libraries.json` 的当前激活书库路径（无记录时默认 `<数据目录>/library`）。
2. `next/app/drifting/src/main.rs`：在 `dr_view_sea::shell::init` 之前调用 `dr_view_account::init`，确保首次运行先出欢迎卡片再出 Markdown 文件夹卡片，并把当前会话令牌传给 `dr_view_feedback::Service::set_session`、账号邮箱传给 `set_account_email`（反馈对话框打开时先填它，2026-11-23）。
3. `next/crates/dr-shell/src/account.rs`：通过 `set_hook` 注入当前账号显示名、状态行、裁切后的圆形头像（`RenderImage`）和登录/退出菜单项；通过 `set_auth_link_handler` 接收 `auth/` 深链。
4. `next/crates/dr-shell/src/settings/registry.rs` 与 `panel.rs`：新增 `Section::Account`（排在外观之前）与 `"account.hosted"` 模块行（`dr_shell::settings::set_module_row`）。

## 测试

在 `next/` 下运行 `cargo test -p dr-account -p dr-view-account -p dr-shell -p dr-platform --locked`：

- `local_only_mode_makes_zero_network_requests`：未配置服务源时零网络请求，状态保持 `SignedOut` 与本地书库。
- `email_sign_up_verification_and_password_sign_in_round_trip`：邮箱注册、未验证拦截、6 位验证码核验、退出、密码重登全链路。
- `email_otp_sign_in_and_password_reset_round_trip`：免密验证码登录、忘记密码验证码重置、旧密码失效与新密码登录。
- `google_oauth_pkce_live_and_cold_start_and_replay_protection`：PKCE S256 挑战生成、冷启动从磁盘恢复 `native-oauth-state.json` 完成交换、重放或篡改 `state` 拒绝。
- `account_library_isolation_preserves_local_and_each_account_separately`：本地书库 → 账号 A → 本地书库 → 账号 B → 账号 A 往返切换，各库 Loro 文档互不污染。
- `a_session_nobody_answered_for_is_asked_about_again`：有会话、没问到是谁的：过一会儿再问；有书开着时不问；问到了就连上。
- `session_expiry_and_offline_startup_keep_account_library_open`：离线启动为 `Offline`、令牌过期为 `NeedsReauth`，均保持当前账号书库打开。
- `profile_update_avatar_crop_and_password_change_rotate_token`：显示名校验、头像裁切为 256×256 JPEG Data URL、移除头像、改密轮换令牌。
- `the_welcome_draws_with_its_consent_line`：欢迎卡画得出同意那一行；按「相关条款」立刻出卡，卡在这一行下面。
- `a_failed_library_swap_keeps_the_account_bar_on_the_open_library`：登录后换库被拒，账号栏和「设置 → 账号」仍是打开着的本地书库、弹出「没能切换书库」，里面的会话和 `libraries.json` 仍是新账号的；之后照同步监督的做法换库成功，账号栏跟上，且没有再启动偏好同步。
- `a_second_state_during_a_held_swap_waits_for_it_to_succeed` / `…_to_fail`：登录的换库还卡在释放书库时，又来一次同一账号的状态；账号栏照旧等着、不弹提示。放行后账号栏跟上、全程没有失败提示；拒绝后账号栏留在本地书库，只有第一次换库的那一条「没能切换书库」。
- `with_no_swap_pending_the_bar_shows_state_as_written`：没有在等换库时，直接写进 `Service.state` 的状态（不经 `apply_account_state`）账号栏照样显示，署名也跟着变。
- `consent::tests::every_language_splits_round_the_terms`：九种语言的同意句都恰好含一个占位，拆开再拼回与原句一致。

## 待协调

- 无阻塞项。M37 偏好同步与 M36 同步 v2 直接复用 `dr_account::AccountService` 的会话令牌与 `HostedClient`。
- **轨道 4（整合协调）**：`apply_account_state` 先更新账号展示，随后异步换库；换库失败或已有释放过程时，目前只记日志，旧库仍保留。请在后续会话状态接线时核对账号展示与实际打开书库的一致性及失败提示；本次没有据此认定数据丢失，也不扩成一轮界面复审。
  - **2026-11-20 修了最小的一版（作者定：照建议做最小的）。** 账号栏和「设置 → 账号」显示的是打开着的那个书库的账号（`dr_view_account::shown_account_state`：平时就是账号状态本身，只有在等换库时才留住开始等那一刻显示的账号，不另存一份常驻的副本）。`apply_account_state` 不用换库时立刻换过去；要换库时先不动，换成了才换；换库失败时账号栏留在原来的账号上，弹一条「没能切换书库」，日志照记。每次书库换完（包括同步监督 `crates/dr-app/src/sync.rs` 后来重试换成的那次），只要打开的书库正是账号要的那个，账号栏就跟上；跟上这一步不启动偏好同步。故意没做的：换库失败以后，账号模块里面的会话还是新账号的（令牌、资料缓存和 `libraries.json` 都不回滚），只是账号栏显示打开着的书库的账号；同步监督会一直重试换库，两者对不上时不启动同步。偏好同步照旧按里面的会话走。更大的那版改法（记一份「已生效」的账号状态、失败时回滚凭据、退出登录先换库）留在分支 `agy/shell-platform-playback-as-left`，没有采用。回归见 `dr-view-account` 的 `a_failed_library_swap_keeps_the_account_bar_on_the_open_library`。
- **轨道 4 / 作者**：本批证据来自合成账号、本机假服务与 GPUI 契约；本机的真服务端 2026-12-25 走过（见上文「对着真服务端走一遍」），线上的 Hosted、真的浏览器 OAuth／深链及跨平台系统钥匙串仍留给后续授权验收。

## 交回

- **包含段落**：M35 账号与登录（`dr-account`、`dr-view-account`、首次运行欢迎步、外壳账号菜单与设置页挂接、多账号独立书库切换）。
- **对 `dr-shell`、`dr-view-shelf` 的改动清单**：
  - `next/crates/dr-shell/src/account.rs`：新增 `AccountViewInfo`、`AccountMenuAction`、`set_hook`、`set_auth_link_handler`、`display_name`、`menu_aria_label`，支持渲染用户头像 `RenderImage` 与底部登录/退出项。
  - `next/crates/dr-shell/src/workspace/sidebar.rs`：左下角账号按钮改调 `account::display_name(cx)` 与 `account::menu_aria_label(cx)`。
  - `next/crates/dr-shell/src/workspace/mod.rs`：`drain_deep_links` 增加 `drain_matching("auth/")` 转发给 `account::handle_auth_link`。本批样书触发位于新增的 `dr-view-account::init`，不是这个文件的改动。
  - `next/crates/dr-shell/src/settings/registry.rs`、`panel.rs`：新增 `Section::Account`、`"account.hosted"` 挂载点并更新分组；`set_module_row` / `open_section` 复用 main 既有接口，`settings/mod.rs` 未改。
  - `next/crates/dr-view-shelf/src/view.rs`：书架左下角账号按钮改调 `dr_shell::account::display_name(cx)` 与 `dr_shell::account::menu_aria_label(cx)`。
- **检查结果**：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`、`cargo xtask check`、`pnpm public:check` 全部通过。
- **待协调**：无。

## 代码位置

- `next/crates/dr-account/src/`：`endpoint.rs`（服务源配置）、`profile.rs`（资料、头像裁切、密码规则）、`session.rs`（令牌存储、并发代数、脱敏资料缓存）、`oauth.rs`（PKCE S256 与深链解析）、`library_registry.rs`（多账号书库目录与隔离）、`client.rs`（HTTP 客户端与 `AccountService`）、`fake_server.rs`（本机回环假服务）、`lib.rs`（集成测试）。
- `next/crates/dr-view-account/src/`：`deletion.rs`（注销的对话框、铃铛那一条、会话被拒之后怎么办）、`lib.rs`（全局服务、`WelcomeStep`、深链与实时换库）、`dialog.rs`（`AuthDialog` 四种认证流）、`consent.rs`（同意条款那一行和它的悬停卡）、`settings_view.rs`（`AccountSettingsView` 资料、头像与改密）。
- `next/crates/dr-shell/src/settings/registry.rs`：`terms_url()`、`privacy_url()`（构建时的条款链接）。
- `next/crates/dr-platform/src/deep_link.rs`：`auth/` 深链同时接受构建 scheme 与 `drifting://`。
- `next/app/drifting/src/`：`library.rs`（`open_active` 按 `libraries.json` 打开当前书库）、`main.rs`（接入 `dr_view_account::init`）。
