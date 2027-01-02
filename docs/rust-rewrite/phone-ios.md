# iPhone 应用

2026-12-25 起。手机版长什么样、手势怎么算在 [phone.md](phone.md)；这一页讲它怎么在 iOS 上跑起来：怎么构建、键盘怎么接、文件怎么选怎么交、哪些东西在手机上关着和为什么、量过的数、还缺什么。

`next/app/drifting-ios` 是第二个可执行程序，和桌面的 `next/app/drifting` 用同一套库、同步、编辑器和界面。两边一样的装配（开库、同步、挂界面）在 `next/crates/dr-app`；只有一边有的留在各自的程序里。

平时打的是开发版（`cc.drifting.next.dev`，链接 `drifting-next-dev:`，「Drifting Next」）；正式版（`cc.drifting.client`，「Drifting」）用一条单独的命令打，走 TestFlight 和 App Store（作者 2027-01-01），见「正式包」。要 iOS 16 及以上的 iPhone。

## 在模拟器里跑

```bash
cd next
cargo xtask ios                         # 构建、装进 iPhone 17 Pro 的模拟器、启动
cargo xtask ios --seed showcase         # 先放一份示例库进去（tiny / lite / heavy / showcase）；已经有库就不动它
cargo xtask ios --device "iPhone 18 Pro"  # 换一台（名字或 UDID）
cargo xtask ios --instance two          # 同一台里另一份数据
cargo xtask ios --debug-bridge          # 带上调试桥；命令最后一行打印怎么连
cargo xtask ios --release --build-only  # 只构建
cargo xtask ios --print-config          # 只打印这一套配置
```

- 要 Xcode（给 SDK 和模拟器）和一次 `rustup target add aarch64-apple-ios-sim`。不要 Xcode 工程，不要开发者账号：程序由 `cargo build` 编，`.app` 由 xtask 拼（`app/drifting-ios/Info.plist` 加字体），签名是临时签名。
- **钥匙串要知道应用是谁。** iOS 按应用的身份存密钥，身份写在签名里；模拟器用的临时签名里没有，模拟器改从可执行文件的一段里读（`app/drifting-ios/Simulator.entitlements`，由 `build.rs` 链接进去）。没有它，钥匙串一读就报错，账号服务起不来，登录和首次启动那张卡都不出现，Agent 的密钥也存不住。真机从描述文件里拿。
- 看登录的界面又不碰官方服务：把 `DRIFTING_DEV_API_BASE_URL` 设成本机一个没人听的端口（开发版才认）。
- xtask 直接调系统目录里的 `simctl`，不走 `xcrun simctl`：Xcode 升级以后，头一次 `xcrun simctl`、`xcodebuild` 会装组件，弹管理员密码框。
- 数据在模拟器给应用的容器里：`Library/Application Support/cc.drifting.next.dev/`，不碰这台 Mac 的库。同一台模拟器只有一份应用，两个 worktree 同时跑要各用一台（`--device`）。
- 本机环境里以 `DRIFTING_` 开头的开发开关会带给应用（`DRIFTING_BOOK`、`DRIFTING_APPEARANCE` 等）。
- 截图用 `simctl io <UDID> screenshot <文件>`；命令会把整行打印出来。桥自己的截图在 iOS 上没有。

### 装到真的 iPhone

```bash
cd next
cargo xtask ios --phone --release               # 构建、签名、装进配对过的那台 iPhone、启动
cargo xtask ios --phone --release --build-only  # 只出签好名的包（手机不在也行）
```

- **无线就能装。** 手机用数据线和这台 Mac 配对过一次、开着「开发者模式」（设置 → 隐私与安全性），以后在同一个 Wi-Fi 里、亮着屏解了锁就装得上。配对了几台时装到连着的那一台；几台都连着就用 `--device` 说是哪一台。
- **签名要两样，都在开始构建以前就查好**（`xtask/src/ios_phone.rs`）：钥匙串里的 Apple Development 证书，和一份描述文件——同一个团队、写着 `cc.drifting.next.dev`、列着这台手机、没过期。命令不会替你去申请；缺哪样、过没过期，它直接说。
- **描述文件怎么来：** 在 Xcode 里随便建一个 iOS App 工程，Bundle Identifier 填 `cc.drifting.next.dev`，Team 选自己，勾着 Automatically manage signing，选中手机，Signing 那一栏不再报错就有了。一年到期，到期再开一次。换了新手机也要这样来一次：许可里列着每一台手机，没列着的装不上。
- 别拿 `cc.drifting.client` 的描述文件顶替：那是正式版的身份，装上去会盖掉手机上的正式版和它的数据。
- 和 `simctl` 一样，`devicectl` 直接调系统目录里的，不走 `xcrun`。
- `--seed`、`--debug-bridge` 只在模拟器上有：它们用的是 Mac 上的文件夹，手机够不着。
- 数据在手机上应用自己的容器里，再装一次是覆盖升级，书还在；删掉应用就没了。

## 正式包

```bash
cd next
export DRIFTING_SENTRY_DSN="$(gh variable get DRIFTING_SENTRY_DSN)"
script/release-ios                    # 出 target/ios-release/Drifting_<版本>.ipa，签好名，等着上传
script/release-ios --unsigned         # 没有证书也能跑：除了签名和打 .ipa，别的都做、都查
script/release-ios --simulator        # 同一个应用的模拟器版，用来看一眼
script/release-ios --build-number 5900.1   # 同一个版本再传一次，编号要比上次大
```

命令只在本机出文件，不上传。上传用 Xcode 自带的 Transporter，或者 `xcrun altool --upload-app`。

- **只从提交打。** 有没提交的改动、版本号带 `-dev`、历史没拉全、缺证书或描述文件，都在编译以前就停，并说缺什么。
- **编号**（`CFBundleVersion`）默认是提交的总数。App Store Connect 里同一个版本的同一个编号只收一次。
- **和开发包不一样的：** 着色器是编好的，图标是桌面那套分层图标（带商店要的大图、深色和染色的样子），官方服务的地址编在里面（和安卓的正式包读同一份 `script/official-service.env`），发布配置和桌面发布的包一样。
- 带符号的 `Drifting.app.dSYM` 放在旁边，自己留着，崩溃报告靠它翻回函数名。

### 签名要的两样

| 什么 | 在哪 | 怎么来 |
| --- | --- | --- |
| Apple Distribution 证书和私钥 | 单独的钥匙串 `~/Library/Keychains/drifting-release.keychain-db`；它的密码在登录钥匙串里，名字叫「Drifting iOS release keychain」。单独放，是为了打包时不弹密码框 | 私钥 2027-01-01 在本机生成，申请文件（CSR）传到苹果后台换证书，再 `security import <下载的>.cer -k ~/Library/Keychains/drifting-release.keychain-db` |
| App Store Connect 描述文件，写着 `cc.drifting.client` 和上面那张证书 | `~/Library/Developer/Xcode/UserData/Provisioning Profiles/` | 苹果后台 Profiles → Distribution → App Store Connect，下载后放进去 |

都是一年到期。和安卓的钥匙不同，**丢了不要紧**：重新申请一张就行，已经装上的人不受影响。

应用要的权限写在 `app/drifting-ios/Release.entitlements`，现在只有自己是谁、自己的钥匙串、TestFlight。以后要加（比如推送），先在苹果后台给 App ID 打开、重做描述文件，再写进这个文件；描述文件没给的，命令会停下来说是哪一项。

### 商店会退包的，打包时先查

`script/release-ios` 每次都查，有一条不对就停：

- 身份是正式的，没有调试桥和热重载，着色器是编好的，认得官方服务；
- 只有 arm64；程序里写的最低系统版本和 `Info.plist` 一致；
- 只链接系统公开的框架；
- 苹果要求说明理由的那几类系统调用（文件时间、启动时间、磁盘空间、偏好设置、键盘列表），用到的在隐私清单里都有。现在是两类：文件时间；磁盘空间，那是 SQLite 打开文件时问一次磁盘是哪种、好选加锁的办法，不看剩多少，苹果没有专门的理由给它，报的是最接近的 `E174.1`；
- 图标里有商店要的 1024 像素大图。

另外几样是写死在包里的：

- **隐私清单** `app/drifting-ios/resources/PrivacyInfo.xcprivacy`。写的是正式版真的会收的八样（姓名、邮箱、用户 ID、图片、作者写的内容、反馈、崩溃、诊断摘要），都不用来追踪。**改了收集的东西，要同时改这里、`PRIVACY.md` 和 App Store Connect 里的隐私问答。**
- **两句权限说明**，九种语言（`resources/<语言>.lproj`）：连局域网（作者自己填的模型服务）、往「照片」里存图（分享面板里的「存储图像」）。后一句没有的话，点「存储图像」系统会直接结束应用。相机、麦克风、位置都不用，所以没有。
- **加密**：`ITSAppUsesNonExemptEncryption` 写的是「否」。应用连 HTTPS 用的是自己带的加密库、标准算法，苹果只有在**法国**上架时才要另外的申报（[苹果的说明](https://developer.apple.com/help/app-store-connect/reference/app-information/export-compliance-documentation-for-encryption)）。所以上架地区先不勾法国；要勾，先向法国的 ANSSI 申报，把回执传上去，再改这一项。
- **最低 iOS 16**（2027-01-01 从 15 改的）：选字菜单用的 `UIEditMenuInteraction` 是 16 才有的，在 15 上一选字就会崩。

### 走过一遍（2027-01-01，模拟器）

正式身份在 iPhone 18 Pro Max 的模拟器（iOS 27）里走的，官方服务只看到登录页，没有注册、没有登录：

- 第一次打开（英文、简体中文两种系统语言）、本地继续、示例书；屏幕键盘写字，写完当场结束再打开，字都在，还回到那一章；新包盖在旧包上装，内容也在。
- 导出 EPUB 到分享面板；素材里的图「存储图像」，系统弹出的用途说明是我们写的那句，存进去了，应用没有被结束。
- 「关于」写的是 iOS 16+，没有「检查更新」（更新归商店）。手机自己的说法在 `dr-i18n` 的 `locales/ios/`，用法和 Windows 那份一样，`sync-locales.py` 不碰它，要手写。

**iPad 也要能走通。** 应用只有 iPhone 形态，但 iPad 装得上，审核员常拿它试。iPadOS 26 起它开在一个窗口里，系统的关闭、最小化、缩放三颗按钮压在左上角，正好盖住设置和导出的返回箭头，点不到，也没有别的路出来。`app/drifting-ios/src/window_controls.rs` 在 iPad 上问系统这三颗按钮占到多高，加进安全区，整页往下让；iPhone 不走这条路。

没走的：真机、真账号登录和同步、TestFlight 装下来的包、苹果服务器那边的校验。

### 用桥操作

连接方式和桌面一样，多一个环境变量 `DRIFTING_DEBUG_BRIDGE_DIR`（xtask 会打印）。手机上多用两样，写法见 [f8-testkit.md](foundations/f8-testkit.md)：

- `input.touch`：一根手指，走 GPUI 的触摸识别。
- `keyboard.*`：直接给系统键盘面对的那个视图发 UIKit 发的消息，答键盘这时看到的文字、选区和组字。它不经过屏幕上的键盘，所以证明不了键盘自己的反应。

`ui.find`、`ui.press` 靠 macOS 的无障碍树，iOS 上没有。

## 键盘

iOS 的软键盘不发按键事件，它改的是一段文字。四处为它做了事，macOS 和 Windows 上都不起作用：

- **回车和删除**是当文字送来的（`"\n"`，和「把光标前一个字换成空」）。输入框先问 `gpui_ime::keys::key_behind`，认出来就当按键走自己的快捷键表，所以分段、并段、列表续号、提交输入框都和桌面一样。
- **键盘自己记着一份文字。** 不是它打的改动要告诉它，否则拼音打到一半点到别处，下一个字母会把丢掉的那几个字母带到新光标处。正文和输入框经 `gpui_ime::Told` 比对，变了就调 GPUI 的 `notify_text_input_changed`。
- **光标那一行不被盖住。** 键盘上面还有一排按钮（`dr-shell` 的 `workspace/phone_keys.rs`），正文把光标行让到那排按钮上面，键盘长高（候选字）时跟着让（`ProseEditor::set_covered`）；左右栏的底边站到键盘上（Agent 的输入框）。键盘多高量的是 `Window::insets()`。
- **收起键盘就是让正文不再有焦点。** 哪儿都没有焦点的时候，GPUI 把动作交给窗口的根，到不了工作区，脚下一行会按了没反应。所以手机上焦点一丢，工作区就接过来（`Workspace::new` 里的 `on_focus_lost`）；桌面不变。反过来，GPUI 和系统收键盘时不动焦点（手指按在正文上往下带过键盘上缘，GPUI 就收），光标会一直闪，再点同一个输入框键盘也不回来；所以键盘的高度从有变成没有时，外壳等 150 毫秒，还没回来就放下焦点（`phone_keys::keyboard_gone`）。窗口不在前面、或 `dr_ui::files::sheet_up` 说系统的纸还开着，就等它们过去再看。

- **正在写的那一格不被盖住**（2026-12-26）。会滚的一页套一层 `touch::in_sight(…)`：格子有焦点、键盘升起或者又写了一行，这一页就在 250 毫秒里滑到那一行刚好露出来为止；手指自己滚开了不拉回来，开着「减弱动态效果」时一步到位。设置的各节、手机上的表单、模板和 Skill 的一页都套着；安卓用的是同一份。以前只有正文会让，设置里靠下的几格一写就压在键盘底下。

- **邮箱那格的键盘带 @，验证码那格只有数字**（2027-01-01）。GPUI 0.3.0 对系统一律说「普通文字」，不给外面改。输入框用 `TextField::takes(Takes::Email / Takes::Code)` 说自己要什么，跟着 GPUI 本来就会转给系统的那份设置走（借「回车键叫什么」那一项，别处都不用它），所以换一格，系统当场重取键盘，离开验证码回到正文也不会留着数字键盘。`app/drifting-ios/src/keyboard.rs` 接在 GPUI 那个文字视图的 `keyboardType` 前面读它，再补上它没有的 `textContentType`：验证码那格答「一次性验证码」，系统收到短信或邮件里的码会提到键盘上面（模拟器里看到系统键盘收下的是 `one-time-code`；真短信、真邮件没有试，要真机）。正文、批注和别的输入框不说，和以前一样。

状态栏的字跟着应用自己的深浅走（作者可以选和系统相反的），不跟系统。

## 选文件和交文件

界面要选文件、要把写好的文件给作者、要用别的应用打开，都经 `dr_ui::files` 一处。桌面上它就是 GPUI 的选择框。手机上 GPUI 没有，应用启动时换成 iOS 自己的两张纸：选用「文件」应用的选择页（`UIDocumentPickerViewController`），交用分享页（`UIActivityViewController`）。碰 UIKit 的在 `dr-platform` 的 `file_sheets.rs`，接线在 `app/drifting-ios/src/files.rs`，界面不知道有它们。

- **选。** 只能选这一处读得了的种类，准多选的可以多选。选中的东西是别人的：拿到读的许可，按 iOS 的规矩协调着读，复制进应用自己的临时夹，马上把许可还掉，后面照旧是一个普通路径。选文件夹是整个复制过来；从文件夹导入文字只复制读得了的几种。关掉选择页就是取消。读不了的按名字说「无法导入文件」，其余照常。图片也在「文件」里选，不碰照片图库，所以没有新的权限说明。桌面上的「从电脑选…」在手机上写「选择文件」。
- **交。** 先在临时夹里用真名写完整，再开分享页；没写成就什么都不交。「已保存」「已导出」等作者真的把它放到哪儿了才说，关掉分享页就是取消。
- **用别的应用打开**是交一份拷贝，名字用素材库里的名字，不给书库里的原件。
- **临时夹**是容器里的 `tmp/drifting-files`，选一次、导出一次各一个夹。`Chosen` 和 `Destination` 手里拿着它，最后一个用完就删；没来得及删的下次启动时清。
- 键盘开着时先收起来，那张纸关了再还给正在写的人。一次只开一张，上一张还在收就等它收完。

## 用浏览器登录

「用 Google 继续」和「通过 Apple 登录」（2027-01-01，服务端有才显示）要去服务端的网页走一趟，再带着码回到应用。iPhone 上不跳去 Safari，用系统给登录准备的那扇小窗（`ASWebAuthenticationSession`，2026-12-26）：网页开在应用上面，走完自己收起来，结果直接交给开它的这个应用。

- **为什么换。** 回来的链接是 `drifting://auth/callback`，两个客户端、所有构建都是这一个。跳去 Safari 的话，iOS 要把这个链接交给登记过 `drifting` 的应用：开发版只登记了 `drifting-next-dev`，登录完回不来；手机上同时有 0.1 的话，会回到 0.1 去。用小窗就不用登记，也不会认错。
- 关掉小窗就是取消，和对话框里的「取消」一样；小窗开不了就说「无法打开浏览器，请重试。」。键盘开着时先收起来，窗关了再还。
- 碰系统的在 `dr-platform` 的 `web_sign_in.rs`，接线在 `app/drifting-ios/src/browser.rs`（`dr_view_account::set_browser`）。桌面和安卓没有接，照旧开系统的浏览器。
- **Apple 登录也用这扇小窗，没有用系统自带的那块登录面板。** App Store 审核要的是有这个登录，不要求是哪一种。原生面板要正式的 bundle id、描述文件里的「Sign in with Apple」权限，和真机真账号才验得了；以后要加，Apple 给的编号在同一个开发者团队下是同一个，两条路进的是同一个账号。见 [M35「通过 Apple 登录」](modules/m35-account.md#通过-apple-登录2027-01-01)。
- 真的 Apple 账号在模拟器里登录过一次（2027-01-01，隐藏邮件地址）；真的 Google 账号没有。真机上两个都没有走过，走过的是本机服务的模拟网页和跳回。

## 在手机上关着的

每一处都在代码里用 `target_os = "ios"` 关，或者干脆没装进 `drifting-ios`。

| 什么 | 为什么 | 手机上怎样 |
| --- | --- | --- |
| Markdown 文件夹 | 应用收起来以后盯不了文件夹，别处改了的字收不进来 | 首次打开没有这一步，设置里没有 |
| 在访达中显示 | 手机上没有访达 | 恢复前副本、打不开的书库，那几行都不出现 |
| 导出 PDF | PDF 用电脑里装的字体排、嵌进文件，手机不给应用读系统字体 | 导出成稿里只有 EPUB 和 DOCX（`Format::OFFERED`） |
| MCP 服务和 `drifting mcp` | 手机上没有别的程序来连 | 没装 |
| 自动更新、只开一份、托盘、⌘Q | 归系统和 App Store | 没装 |
| 崩溃时的 minidump | 要另起一个进程来写，iOS 不许 | Rust 的 panic 照常记下、下次启动照作者的选择上报；原生崩溃不记 |
| 系统字体 | GPUI 0.3.0 在 iOS 上读不了（见下） | 字体列表只有自带的几种 |
| 剪贴板里的富文本 | GPUI 在 iOS 上只收纯文本 | 格式由 `dr-platform` 的 `clipboard` 另外写、另外读（`public.html`），拷贝到别处和应用内粘贴都带格式 |

退出时才做的事换了时机：iOS 不通知就能结束一个收起来的应用，所以平时攒着写的几样（输入框里停在半路的字、写了一半的批注、今天的字数、打开着的页、设置）在作者离开应用时当场写完（`save_when_put_away` → `dr_shell::quit::put_away`），离开前台和进后台各写一次：从切换器里直接划掉的应用可能只收到前一次。正在拼的字不动，什么也不关，回来接着写。正文不等这一步，每次改动当场已经在库里。试过：换一章、立刻去别的应用、结束进程，再开还是那一章，字也在；写 8 句、切走 1 秒或 8 秒、结束进程，再开今天的字数正好多这 8 句（以前一个字也不多）。

从旧 iPhone 的备份恢复出来的新 iPhone 是另一台设备：应用把 `identifierForVendor` 交给书库（`this_device`，[机器指纹](foundations/f2-store.md)），不一样就换安装 id 和写入身份，两台同时写的字、各自的今日字数都不互相盖。

## 中国大陆区没有 Agent

从中国大陆区的 App Store 来的人，在 iPhone 上没有 Agent，右栏「Agent」那一页只写着为什么（作者 2027-01-02）。苹果要求在大陆区提供生成式 AI 的应用交备案材料，我们没有，所以那里不提供。桌面和安卓没有这条。

- **看的是 App Store 账号的区**，不是手机设置的地区，也不是界面语言（`dr_platform::storefront`）。问的是 StoreKit 的 `SKPaymentQueue.defaultQueue.storefront`，启动时问一次，每次回到前台再问一次，没有答案就隔一会儿再问，最多五次（刚启动那一下常常没有）。
- **读到过一次别的区，就一直有 Agent，不再问。** 用外区账号下载、再切回大陆区账号的人不受影响（作者：「太严格了吧」）。只读到过大陆区的没有；这样的人以后换到别的区，Agent 就出现。删掉应用重装算重新开始。
- 第一扇窗口等不了商店回话：先照记下的答案画（本机设置里的 `storefront`，不同步），从没问到过就看手机设置的地区；地区只是先顶着，不算「读到过」。
- **开发版不问商店，一律有 Agent。** 要看没有它的样子：`DRIFTING_STOREFRONT=CHN cargo xtask ios`；要走真的 StoreKit 那条路：`DRIFTING_STOREFRONT=store`。正式版不认这个变量。
- 开关是 `dr_ui::agent`：`shown(cx)` 是假的时候，右栏「Agent」那一页还在，里面只有一句说明（`phone.agentNotOffered`）：不留它，用的人会以为应用坏了。那句只陈述哪里能用，不写成教人换账号。别的通到 Agent 的地方都不画——选字后的「交给 Agent」（键盘上那排和系统菜单）、条目卡、批注卡和整页批注、写批注的卡、批注来源里的「Agent」、主页的卡片和「主动建议」、项目模板和模板预览里的「写给 Agent」、设置里的「模型与 API」「Agent」「Skill」，隐私说明也不提 AI。Agent 的代码照常装着、不动已有的对话和记忆：换回别的区，原来的都在。
- 以后手机上别处新加一处通到 Agent 的入口，也要先问 `dr_ui::agent::shown`。
- 从别的设备同步来的东西如实显示：「Agent 未读改动」、最近删除里「Agent 删的」还是这么写。

## GPUI 在 iOS 上的问题

- **系统界面字体以外的系统字体读不出来，而且会崩。** iOS 26.5 的 CoreText 把等于 0 的字体特征（字重、宽度、倾斜）给成布尔值，`gpui_platform_apple` 0.3.0 只认数字，于是按名字要的系统字体都算坏的（苹方、Helvetica、Arial、Georgia、Menlo 都试过）；GPUI 给找不到的字体找替补，一个也找不到就 panic。绕法：Drifting Sans 在 iOS 上多登记一个名字，占住替补名单里的一格（`dr-ui/src/fonts.rs` 的 `last_resort`）。升级 GPUI 时先看上游修了没有。
- **光标在最前面时，删除键到不了应用。** 它的 `deleteBackward` 在开头直接返回，所以一章第一段的标题级别、列表不能用删除键去掉。
- 文件选择、在访达里显示、用别的应用打开、系统对话框，在 iOS 上是空的或者直接报错。选文件和用别的应用打开自己接了（见「选文件和交文件」）。

## 选字菜单

字旁边的「拷贝 / 粘贴 / 批注 / 交给 Agent」是 UIKit 的 `UIEditMenuInteraction`（`src/text_menu.rs`；什么时候出、有哪几项见 [phone.md](phone.md)）。它挂在一层盖住窗口、不接触摸的 `UIView` 上，GPUI 的那个视图不用动。拷贝、粘贴这些不自己造：UIKit 按这层视图的 `canPerformAction:` 给出它自己的命令，我们只挑出来排好，再接上自己的两项。

这样做不只是好看。iOS 上应用自己去读别的应用拷来的字，系统会先问作者「允许粘贴」；作者亲手点了系统菜单里的「粘贴」，就不问了。在模拟器（iOS 27）里对照过：同一段外来的字，应用自己读，系统日志是「Paste requires user authorization」，点系统菜单是「Paste allowed silently」。点了十一次，两次顶上闪过一条「粘贴自…」的告知（日志说那一刻按钮被挡住了），不用点，字照常进去；没查出规律。所以读剪贴板必须在 `paste:` 回来的当时做，不能放到后面。菜单刚冒出来的一瞬间点它，系统不理。

## 两指缩放

GPUI 0.3.0 只跟一根手指，不认捏合，但它有捏合这个事件（Mac 的触控板会发）。`src/pinch.rs` 在 GPUI 的那个 `UIView` 上挂系统自己的 `UIPinchGestureRecognizer`，把每一步转成同一个事件（`PlatformInput::Pinch`）：两指的中点，和这一步变大变小的比例。认出来的那一刻，系统会取消 GPUI 手里的单指触摸，所以推到一半的平移就停在那里。两根手指很少同时抬起，先抬一根时中点会跳到另一根上，所以少于两根就算这次结束，停在最后的中点；再放下算新的一次（`dr_ui::touch::Fingers`）。画布用 `touch::pinches` 接（[phone](phone.md)）。

iOS 在识别器要开始的那一刻，会去问手指按着的那个视图同不同意（`gestureRecognizerShouldBegin:`），不管识别器挂在哪一层。GPUI 的视图只替自己的返回手势答话，别的一律答不行，所以捏合起初一次都没开始过，图只跟着一根手指走。`src/pinch.rs` 接在那个方法前面：捏合放行，其余照旧问 GPUI。上游已经有人修了，还没合并：[zed-industries/gpui#852](https://github.com/zed-industries/gpui/pull/852)。带着它的 GPUI 发布以后，这一段就能删。

这一段电脑上的测试碰不到，要在模拟器里用两根手指试（岛屿、关系图、时间线 2026-12-26 都试过：手指中间那一处不动，捏完单指照常）。

## 刚打开的那一下

系统在场景连上以后就淡出启动画面，不等应用画出什么。GPUI 的窗口要到下一轮才开，离第一帧约有十分之一秒，这段时间底下什么都没有，就是黑的：2027-01-01 录屏逐帧读颜色，浅色下每次冷启动都先从白暗到一半灰，再跳回纸色。

`app/drifting-ios/src/first_frame.rs` 在场景连上的那一轮里先放一个只有纸色的窗口，GPUI 的窗口盖上来就撤掉；GPUI 那层视图在第一帧之前也是纸色。改完再录，浅色从白直接到纸色，深色一路变亮，都没有再暗下去。

## 帧率

屏幕能到 120 的 iPhone，要两样都做才给 120，少一样就是整整 60：

- `Info.plist` 里有 `CADisableMinimumFrameDurationOnPhone`。`main.rs` 有一条测试看着它。
- 要帧的那个 `CADisplayLink` 说清楚自己要多少。GPUI 0.3.0 建它的时候没说，也不给外面；但系统每一帧都把它交给场景代理的 `renderFrame:`，`src/frame_rate.rs` 接在那个方法前面，给它设成 80–120、要 120，再照原样往下走。没有东西要画时它本来就停着，不多耗电。已报上游（[zed-industries/gpui#1032](https://github.com/zed-industries/gpui/issues/1032)）。升级 GPUI 时看一眼：上游自己设了，就把这个文件删掉；方法改了名字，日志里会有一行警告，帧率退回 60。

低电量模式、机身太热、「限制帧速率」打开时，系统照样只给 60。

量法：启动时带 `DRIFTING_DEV_FRAMES=<秒>` 和 `DRIFTING_DEV_PROBE=-`。打开三秒以后，先空转那么久（屏幕多久来要一帧，`frames_asked`），再每一帧都把整个窗口重画那么久（`frames_drawn`），各报中位、95%、99% 和最长的间隔。`screen` 那一行说屏幕最多多少帧、是不是低电量模式。

2026-12-26，iPhone 18 Pro Max（iOS 27.3），发布配置，各量 5 秒：

| | 空转的中位 | 整窗重画：中位 / 99% / 最长 | 5 秒里重画的帧数 |
| --- | --- | --- | --- |
| 只有 `Info.plist` 那一项 | 16.67 ms | 16.67 / 16.75 / 16.75 ms | 301 |
| 两样都有 | 8.33 ms | 8.33 / 8.41 / 8.42 ms | 602 |

## 量过的

2026-12-25，发布配置（`cargo xtask ios --release`），iPhone 17 Pro 模拟器（iOS 26.5），这台 Mac 上，示例库 showcase，打开着「夜车」的一章。模拟器用的是 Mac 的处理器，数字只能用来跟以后的自己比，不能当真机的数。

| 量什么 | 结果 | 怎么量的 |
| --- | --- | --- |
| 冷启动到首帧 | 从程序开始算中位 250 ms（231–269）；从敲下启动命令算中位 821 ms（728–881），里面有 `simctl` 自己的时间 | 连着 10 次：结束应用、等 2 秒、`simctl launch`，读 `DRIFTING_DEV_PROBE` 的 `first_frame` |
| 可执行文件 | 149 MB，去掉符号 114 MB，gzip 以后 47 MB；另有字体 73 MB | `ls`、`strip`、`gzip -c` |
| 打开一章以后的内存 | 33 MB；左右栏和时间线都开过一遍以后 35 MB | `footprint -p <进程号>`；显存不在里面 |
| 推稿纸（左右各推开、推回，时间线推起） | 每帧中位 16.7 ms，95% 在 21.7 ms 以内。启动后头一次推开左栏有一帧 77–110 ms，之后没有超过 25 ms 的 | `simctl io recordVideo`，用 `ffprobe` 读相邻两帧的间隔 |
| 甩正文 | 每帧中位 16.7 ms，最长 25 ms | 同上 |

2026-12-26，一帧画下来要多少处理器时间（`DRIFTING_DEV_FRAMES`，每帧整窗重画，同一段时间里进程的处理器时间除以帧数），发布配置，同一个模拟器，示例库 lite。120 帧时一帧有 8.3 ms。当天按真机试用改的那一轮，改前改后一样。

| 开着什么 | 每帧 |
| --- | --- |
| 作品主页 | 2.2 ms |
| 一个人物 | 2.4 ms |
| 长章节 | 3.6 ms |
| 岛屿铺满（317 条线） | 4.9 ms |

同一天在真机上（iPhone 18 Pro Max）每帧整窗重画：先一次 602 帧、5 秒，中位 8.3 ms；晚上换上新的一版再量，只有 435 帧，95% 在 33 ms 以内。后来停在作品主页上再量两次，都是 601 帧，中位 8.33 ms；435 帧那一次没有再出现，原因没有查清。作者用着是顺的，不再量了。

## 还没有

- 收到后台时等着的改动立刻开始传，但不等它传完，也不做桌面退出时的那次历史留底；回到前台照常接着传。
- 选中文字的把手是自己做的（见 [phone.md](phone.md)），没有系统的放大镜。
- 接上实体键盘时快捷键不起作用（GPUI 在 iOS 上不发按键）。
- 日志只到标准错误，手机上看不到；要文件就在模拟器里带 `DRIFTING_LOG_FILE=1`。
- 启动画面是系统底色，淡出以后是纸色（见「刚打开的那一下」）；在设置里定了深色、系统是浅色时，还是先白后深。开发包的图标（`app/drifting-ios/icons`）没有深色和染色的样子，正式包有。
- 只有竖屏。横过来排得开（试过），但左右两边的刘海没有让开，也没人设计过，所以先在 `Info.plist` 里关了。只装 iPhone 形态，iPad 上是一个手机大小的窗口。
- 同步、登录、Agent 的网络请求没有在手机上用真账号试过。
