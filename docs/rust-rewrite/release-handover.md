# 新版第一次发布（0.2.0）交接清单

2026-11-20 写。新版（`next/`，Rust + GPUI）第一次正式发布、接替 0.1 时要做的事：哪些已经准备好了，哪些必须作者动手，按什么顺序，哪一步以后回不去。设计在 [f7-platform.md 的「交接设计」](foundations/f7-platform.md#交接设计) 和 [m42-update.md](modules/m42-update.md) 的「旧版那头的交接」；这一页只讲做法。

## 一句话

已经装着 0.1 的人什么都不用做：0.1 最后一版查到新版，先把书誊好（交接），再把自己换成新版；新版第一次打开时自己弹出导入对话框，从 0.1 的数据里导入书（只弹这一次，入口一直在「全部项目」左栏）；登录和 API Key 直接读得到。为了这件事，新版要用 0.1 的「身份」（同一个 bundle id、同一把更新钥匙、同一个安装位置），而这个身份平时绝不能出现在开发构建里。

## 已经准备好的（不用作者动手）

| 件 | 现在是什么样 |
| --- | --- |
| 正式身份的开关 | `dr-platform` 有 `release-identity` 特性，打开后程序就是「Drifting」（`cc.drifting.client`、`drifting:` 链接、旧版的钥匙串）。只有打包脚本的 `--release-identity`（Windows 是 `-ReleaseIdentity`）会打开它，发布工作流用。平时所有构建、测试、CI 都还是开发身份「Drifting Next」。`cargo xtask check` 拦着别处打开它；它和调试桥、热重载放在一起编不过；`cargo xtask check-binary` 能从打好的程序里认出是哪个身份 |
| 新旧两版的数据文件夹 | 见下面「新版第一次打开时」。核实过会撞，已经修好：新版自己的东西放在 0.1 文件夹的**旁边**，0.1 的书库和登记表一个字节都不动 |
| 预编译着色器的开关 | `script/bundle-mac --precompiled-shaders`：不带 App 的默认特性编，Metal 着色器在编译时预编好，窗口第一次画的时候不用再现编。这台机器 2026-11-20 装了 Metal Toolchain，照第 2 步验过 |
| 发布工作流 | `.github/workflows/release-next.yml`：检查、macOS 打包签名公证、更新包签名、符号上传、带上 0.1 最后一版的 `latest.json`、Windows 两个架构、建草稿 Release，三个平台都打好以后才写进三个键齐全的 `update.json`。2027-01-01 从 `next/script` 挪进来的，推 `v*` 标签就跑（`v0.1.*` 除外） |
| 旧版那头 | 已经做了，而且已经发出去了：0.1.0-alpha.11 和 alpha.12 都带着交接和「先读 `update.json`、读不到再读 `latest.json`」（提交 `c788d72b2`）。0.1 的发布流程本来就只出 `latest.json`，不会出 `update.json` |
| 开发身份的安装包 | `next` 工作流每次运行都把 macOS 的 `.dmg`（跑测试之前，debug 构建）和 Windows 两个架构的安装包（单独的 `windows-installer` 任务，`dist` 档：和正式发布同一档的优化构建，装上、启动一遍才上传）作为运行产物传上去（名字带平台和提交号，留 7 天），作者在虚拟机里实机验收用（见「Windows 这一半」） |
| 第一次打开时带去导入 | 这台设备第一次显示「全部项目」时，找到 0.1 的书库就自己弹出导入对话框，只弹一次；登录着的账号只在这次导入会被放行时才弹（账号在本机和服务端都是空的）。见 [m10 的「第一次打开时自己弹出」](modules/m10-import.md#第一次打开时自己弹出2026-11-20) |
| 本机演练 | 开发身份的包上，用一次性密钥和本地清单走完「打包 → 签更新包 → 写清单 → 查到 → 下载验签 → 换包」，见文末「本机演练」 |

## 新版第一次打开时（数据文件夹）

正式身份下，系统给新版的数据文件夹就是 0.1 的那个（macOS `~/Library/Application Support/cc.drifting.client`，Windows `%LOCALAPPDATA%\cc.drifting.client`），而两版用同样的名字放书库：都有 `libraries.json`，账号的书库都叫 `libraries/account-<一串十六进制>/`，同一个账号算出来的名字一模一样。

改之前，用合成的 0.1 数据文件夹在临时目录里试过（测试 `next/app/drifting/src/data_folder_tests.rs`，留作负对照）：

- 一般的 0.1 用户（有 `libraries.json`）：新版读不懂 0.1 的登记表，账号服务起不来（App 会退到一个临时文件夹，登录状态等于丢了）；新版自己的书库、设置、设备身份等文件直接落在 0.1 文件夹的根上。
- 没有登记表的 0.1 文件夹：新版写一份自己格式的 `libraries.json`，还在 0.1 账号书库的文件夹里建自己的库；这之后「导入 Drifting 0.1」按 0.1 的规矩认为登记表坏了，一本旧书都找不到。

现在的做法（只改了 `dr-platform` 的路径和 App 入口用哪个文件夹）：

| | macOS | Windows |
| --- | --- | --- |
| 0.1 的文件夹：新版除了 MCP 状态（根上的 `mcp/` 和各书库的 `libraries/<id>/mcp/`）什么都不写，导入时从这里找旧书 | `~/Library/Application Support/cc.drifting.client` | `%LOCALAPPDATA%\cc.drifting.client` |
| 新版自己的东西：书库登记表、书库、设备身份、设置、下载的更新、崩溃记录 | `~/Library/Application Support/cc.drifting.client.v2` | `%LOCALAPPDATA%\cc.drifting.client.v2` |
| 两版共用、留在原处的 | 外部 Agent 的连接文件，路径已经写在作者的 Codex、Claude Code 配置里。0.1 是按书库放的：注册表以前的那个书库在 0.1 文件夹根上的 `mcp/`（新版把它当自己的文件夹，开着哪个书库都能用），本机书库和账号书库在各自的 `libraries/<id>/mcp/`（2026-11-21 起新版照原样一并接上，只在新版打开的是它主人的书库时看得到书；之前这两种在新版里连不上）。见 [m32 的「0.1 各书库的外部 Agent 连接」](modules/m32-mcp.md#01-各书库的外部-agent-连接2026-11-21)，那里还有三条待作者定的 | 同左；Windows 上新版每次启动换端口，并把新端口写进这些连接文件 |
| 日志 | `~/Library/Logs/cc.drifting.client` | `%LOCALAPPDATA%\cc.drifting.client.v2\logs` |

为什么放在「旁边」而不是 0.1 文件夹「里面」的子文件夹：0.1 最常见的本地书库，它的根就是整个 0.1 文件夹；导入有一道保护，不许把导入结果放进来源书库的里面。放在里面的话，最常见的那种旧书库会被拒绝导入（也试过，报 `reimport requires a new destination`）。

顺带的好处：新版不碰 0.1 的书库和登记表，作者万一要手动装回 0.1，0.1 打开的还是它离开时的样子（只是看不到在新版里新写的东西）。

文件夹名 `cc.drifting.client.v2` 作者 2026-11-20 确认就用它；**发了 0.2.0 以后就不能再改**（老用户的书在那里）。

## 发布顺序

| 步 | 谁 | 做什么 | 要什么 |
| --- | --- | --- | --- |
| 0 | ~~作者~~ | ~~先定「要作者定的事」那几条~~ 2026-11-20 都定了，见下面「作者定了的事」 | — |
| 1 | 作者 | 在仓库 Settings › Secrets and variables › Actions 里加新变量（已有的证书、公证、更新钥匙、Hosted 地址都不用动，0.1 的发布已经在用；证书必须就是 0.1 在用的那张 Developer ID，同一个团队，钥匙串里的登录和 API Key 才读得到、不弹框） | `DRIFTING_LAST_V1_TAG`：最后一个 0.1 Release 的标签。变量 2026-11-21 加的，2026-12-26 改成了 `v0.1.0-alpha.17`；之后再发 0.1，就跟着改成那时最后一个标签。要开崩溃上报再加 `DRIFTING_SENTRY_DSN`、`SENTRY_ORG`、`SENTRY_PROJECT`（变量）和 `SENTRY_AUTH_TOKEN`（`release` 环境的密钥）；整张表在工作流文件开头 |
| 2 | ~~作者~~ 监管会话 | ~~本机装 Metal Toolchain，打一个预编译着色器的开发包看一眼~~ 作者 2026-11-20 同意装，当天装了、验过，见下面「验证预编译着色器」 | — |
| 3 | 作者 + 监管会话 | 真实条件下的验收（[progress.md](progress.md)「等作者的事」第 3、4 条），尤其导入自己的 0.1 库；Windows 实机手测挡发布，在 ARM 虚拟机里用 CI 产物里的开发身份安装包照 [m43 的清单](modules/m43-windows.md)走（见「Windows 这一半」） | CI 产物、Windows 11 ARM 虚拟机 |
| 3½ | 已发，2026-12-26 | `v0.1.0-alpha.17`，作者说「alpha17你可以发」（起因是 2026-12-25 用真实库测出来的）：到 alpha.16 为止，交接有两种情况永远盖不上章，照提示再打开多少次，导入都还会拦（缓存被同步重写过、版本号没变的正文；删之前改过的章）。alpha.17 修了，见 [m10-import](modules/m10-import.md)「用真实的 0.1 库重测」。`DRIFTING_LAST_V1_TAG` 同一天指到了它 | — |
| 4 | 监管会话，2027-01-01 做了 | 改版本号：在 `next/` 里跑 `cargo xtask version 0.2.0`，它把桌面、iOS、安卓三个 App，`dr-platform`、`dr-account`、`dr-sync` 和 `Cargo.lock` 一起改掉（不带版本号只列出各处现在是什么）；**钉住迁移**：`cargo xtask check --only migrations` 打印每个迁移的 SHA-256，逐个填进 `next/xtask/src/gates/migrations.rs` 的 `PINNED`（11 个，`None` 换成 `Some("…")`），从这一版起谁改了已经发出去的迁移，检查就会红；看一眼 `next/crates/dr-import-v1/src/gate.rs` 的 `LAST_RELEASE_URL` 还是不是最后一个 0.1 的 Release 页（现在是 `…/releases/tag/v0.1.0-alpha.17`；不能用 `releases/latest`，新版一发布那就是新版自己）；写发布说明 `docs/releases/0.2.0.md`（第一行 `# Drifting 0.2.0`，先中文后英文，纯文本），带上下面「作者定了的事」里要写进发布说明的两句：Windows 第一次运行 SmartScreen 会提示；升级前先在每台设备上把 0.1 同步完 | — |
| 5 | 监管会话，2027-01-01 做了 | 把工作流挪进来：`git mv next/script/release-next.draft.yml .github/workflows/release-next.yml`；**同一个提交里**把 `release.yml` 的触发改成 `tags: ['v0.1.*']`（现在两个都认所有 `v*` 标签），并把 `scripts/check-ci-contract.mjs` 里「release.yml 必须认 `v*`」那条改成新的规矩；跑 `pnpm ci:contract:check`、`cargo fmt --all --check`、`cargo xtask check`；本地 `next/script/check-release v0.2.0`（版本号漏改的地方、没钉住的迁移、没写的发布说明、旧版下载地址不对，它都会点名） | — |
| 6 | 作者同意后推 | 先在要发的那个提交上手动跑一轮完整检查，全过才打标签：`gh workflow run next.yml --ref main`（平时只有夜里跑，推送不触发）。然后 `git tag v0.2.0 && git push origin main v0.2.0`，等工作流跑完，出草稿 Release。草稿谁也看不到，装着的 App 也不会收到 | — |
| 7 | 作者 | 检查草稿：文件齐（`Drifting_0.2.0_macos_arm64.dmg`、`Drifting_0.2.0_aarch64.app.tar.gz` 和 `.sig`、`Drifting_0.2.0_windows_x64-setup.exe`、`…_arm64-setup.exe` 和各自的 `.sig`、`update.json` 里正好 `darwin-aarch64`、`windows-x86_64`、`windows-aarch64` 三个键、`latest.json` 的版本是最后一个 0.1 标签（现在是 `0.1.0-alpha.17`，仓库变量 `DRIFTING_LAST_V1_TAG`）、`SHA256SUMS.txt`）。没有 `update.json` 就是有个 Windows 任务失败了，重跑它，别发。**任何一步重跑过，都要等最后一步 `complete` 也跑完再看、再发**：macOS 那一步重跑会把校验和文件换成只有 macOS 的，`update.json` 里的签名也还是旧包的 | — |
| 8 | 作者 | 用草稿里的包，在**不是日常用的** macOS 用户（或虚拟机）和 Windows 虚拟机里把「0.1 → 新版」走一遍：先装最后一个 0.1（现在是 alpha.17；alpha.16 和更早的交接有盖不上章的毛病，拿来验收结论是错的）、写几个字、登录、存一个 API Key，关掉；再把草稿里的 DMG 装上去（Windows：直接运行草稿里的 `…_arm64-setup.exe`，它会装进 0.1 的同一个文件夹，等于 0.1 更新器做的那一步，见 m43 清单第一节最后一条），打开看：书能导入、登录还在、API Key 还在、`drifting:` 链接能跳进来，「已安装的应用」里只有一个 Drifting。正式身份的包会读写那台机器上正式版的数据，所以**不要在日常账户上做**。要连 0.1 更新器自动换包那一下也验，就在私有测试仓库用测试密钥跑一遍工作流（[f7「下一个里程碑建议」](foundations/f7-platform.md#下一个里程碑建议)第 1 条） | 一台干净的 Mac 账户或虚拟机、Windows 虚拟机 |
| 9 | 作者 | **点 Publish**，「Set as the latest release」要勾着，「Set as a pre-release」不要勾：装着的 App 读的是 `releases/latest/download/` 下的清单，不是最新的 Release 谁也收不到。这一下就是把新版推给所有人，也是回不去的那一点（下一节） | — |
| 10 | 监管会话 | Publish 后重建官网：下载按钮按文件名直链最新 Release，文件名的格式没变（`Drifting_<版本>_macos_arm64.dmg`、`Drifting_<版本>_windows_x64-setup.exe`）。版本号由 `scripts/design-assets/landing/version.mjs` 取：新版的版本号还是 `0.2.0-dev` 时用 0.1 的，第 4 步改成正式版本号以后就用新版的 | — |

装着更早 0.1（alpha.10 以前、只读 `latest.json`）的人也不会跳过交接：新版的 Release 原样带着最后一个 0.1（现在是 alpha.17）的 `latest.json`，他们先升到那一版，它下一次检查时读到 `update.json`，装新版之前先交接。所以不用专门「等大家都升到最后一版」。只有自己手动下载新版 DMG 的人会跳过交接，导入时被拦下、给「仍然导入」（M10）。

**0.2.0 发布以后不再发 0.1**（作者 2026-12-29 定）。再发一个 0.1 会成为「最新」的那个 Release，它下面没有 `update.json`：装着新版的 App 检查更新会报错，装着 0.1 的人又会停在 0.1。出了问题只发 0.2.1。

0.2.0 发布之前要是还想再发一个 0.1（比如 alpha.18 修个问题）：照 `docs/releasing.md` 发，它的 Release 不会带 `update.json`；然后把 `DRIFTING_LAST_V1_TAG` 和 `gate.rs` 的 `LAST_RELEASE_URL` 都改成新的标签。

### 以后每一版（0.2.1 起）

1. `cargo xtask version 0.2.1`；这一版新加的迁移按第 4 步钉住（已经钉住的不动）；写 `docs/releases/0.2.1.md`（第一行 `# Drifting 0.2.1`）。
2. `next/script/check-release v0.2.1`，再跑 `next/README.md`「检查」里的四条和 `pnpm public:check`。
3. 作者同意后推标签；检查草稿（第 7 步）；作者点 Publish（第 9 步）；重建官网（第 10 步）。

**两个手机版**（2027-01-01）不在工作流里打：正式签名的钥匙只在作者的 Mac 上，不放进 GitHub。在推了标签的那个提交上，本机打。

- **安卓：** `script/bundle-android --release-identity`，等工作流把草稿做完，把 `Drifting_<版本>_android_arm64.apk` 和 `android.json` 传进同一份草稿（`gh release upload v<版本> <两个文件>`）。**每个 Release 都要带着 `android.json`**，没有新的安卓包就把上一版的那份原样再传，否则装着的手机从那一版起谁也收不到新版（[phone-android.md](phone-android.md)「正式包」）。
- **iPhone：** `script/release-ios`，把 `.ipa` 传到 App Store Connect，先 TestFlight（[phone-ios.md](phone-ios.md)「正式包」）。和 GitHub Release 没有关系，不必同一天。

### 验证预编译着色器（第 2 步）

装 Metal Toolchain（Xcode 的一个单独下载，约 840 MB；换一台机器打包时要再装一次）：

```bash
xcodebuild -downloadComponent MetalToolchain
```

在 `next/` 里打一个开发身份、预编译着色器的包（release 档案，几分钟到十几分钟）：

```bash
script/bundle-mac --precompiled-shaders --open
```

查包里的程序确实是预编译的着色器、不是正式身份：

```bash
cargo xtask check-binary --precompiled-shaders "target/bundle/Drifting Next.app/Contents/MacOS/drifting"
```

打开的窗口里字、按钮、阴影、玻璃都正常画出来，就说明预编译的着色器能用。这个包是开发身份「Drifting Next」，不碰正式版的数据，可以放心开。

2026-11-20 在这台机器上做过一遍（Xcode 27.2，Metal Toolchain 27B47）：包打出来了（release 档案，209 MB，程序 131 MB），`check-binary` 报「precompiled Metal shaders」「not the release identity」；用一个一次性的 profile 打开，首次引导那一屏的字海、卡片、字和按钮都画出来了（截了窗口的图看的）。阴影和玻璃在这一屏上不多，作者打开日常界面时再扫一眼就行。CI 的发布任务用的是 GitHub 的 macOS 机器，草稿工作流里有一步每次先装 Metal Toolchain；那一步要等工作流第一次真跑才算验过。

## 回不去的那一点

**点了 0.2.0 的 Publish 以后，就只能往前修，不能靠更新退回 0.1。**

- 新版拒绝比自己旧的版本（M42 的「降级」），0.1 的更新器在换包那一刻已经被新版替换掉了。发现问题只能发 `0.2.1`。
- Publish 之前都能反悔：草稿删掉，修好以后用新版本号重新打标签（移动已推的标签要作者每次同意强推）。
- 真要退，只能让人手动装 0.1 的 DMG。因为新版不碰 0.1 的书库和登记表，装回去的 0.1 打开的是它离开时的书；在新版里写的东西 0.1 看不到。

## 两个平台一起发（作者 2026-11-20 定）

`0.2.0` macOS 和 Windows 一起发。`update.json` 从第一版起就是三个键：`darwin-aarch64`（Mac 的更新包 `.app.tar.gz`）、`windows-x86_64` 和 `windows-aarch64`（两个 Windows 安装包本身）。

为什么一个都不能少（读的是 0.1 用的 `tauri-plugin-updater` 2.10.1）：0.1 的更新器依次读两份清单，**拿到第一份能读懂的就停**，不会再去读 `latest.json`；然后它**先找本平台的下载地址、再比版本号**。`update.json` 里少了哪个平台，那个平台上的 alpha.11、alpha.12 每次检查都报「找不到这个平台」：不升级，设置里一直显示检查失败。

所以工作流是这样排的：

- Mac 那一步建草稿时只放 DMG、更新包、`latest.json`，**不放 `update.json`**；它算好的 Mac 那一段先存在工作流里。
- 两个 Windows 安装包都打好、签好以后，最后一步（「add Windows and update.json to the draft release」）把三段合成一份 `update.json`，核对正好是这三个键、每个都有签名、地址都指向这一次的文件，先传安装包、再传 `update.json`。
- 哪个 Windows 任务失败，草稿里就没有 `update.json`：这样的草稿就算误点了 Publish 也不会把任何人升级（只是要手动下载）。处理办法是重跑失败的任务，**不要发这样的草稿，也不要自己手写一份缺平台的 `update.json`**。
- **绝对不要**：给 Windows 的键填 0.1 的安装包（版本号是全清单共用的，Windows 会每 3 小时把 0.1 重装一遍）；也不要用不分平台的清单写法（顶层直接写 `url`、`signature`），那样 Windows 会去下 macOS 的包。

## Windows 这一半

| 件 | 怎么做 | 现在的状态 |
| --- | --- | --- |
| 安装包 | NSIS，`next/script/bundle-windows.ps1 -BuildProfile dist -Target <x86_64 或 aarch64>-pc-windows-msvc -ReleaseIdentity`，出 `Drifting_<版本>_windows_x64-setup.exe` 和 `…_arm64-setup.exe`。不要管理员权限，装到当前用户下 | 工作流里每个架构一个任务；开发身份的安装包 CI 每次都打、装一遍、升级一遍、卸一遍（`check-windows-installer.ps1`） |
| 从 0.1 原位升级 | 0.1 最后一版的更新器下载新安装包、验签，用 `/P /R /UPDATE /ARGS` 运行它，自己马上退出。新安装器装进**同一个**文件夹 `%LOCALAPPDATA%\Drifting`（之前装在别处的，按 `HKCU\Software\drifting\Drifting` 记下的位置），改写同一个卸载项（「已安装的应用」里还是一个 Drifting）、同一个 `drifting:` 协议键；最多等旧进程 10 秒，被动模式下再结束本用户残留的同名进程；`/UPDATE` 时不动开始菜单和任务栏上已有的固定；装完把新版打开 | 安装位置、卸载项、厂商键、协议、`/P /UPDATE` 都对着旧版 Tauri 安装器写的，CI 上验过开发身份那一套；**正式身份的安装包没在 Windows 上打过**，从 0.1 真升级一次是实机验收（m43 清单第一节最后一条） |
| 数据 | 0.1 的 `%LOCALAPPDATA%\cc.drifting.client`（书库、登记表、WebView2 的 `EBWebView/`）新版除了 MCP 状态（`mcp\` 和 `libraries\<id>\mcp\`）不写；新版自己的东西在 `%LOCALAPPDATA%\cc.drifting.client.v2`，日志在它的 `logs\`；程序在 `%LOCALAPPDATA%\Drifting`，卸载只删程序自己的文件，书不在那里 | 测试按 Windows 的规则也跑一遍（不管在哪个系统上跑），含程序文件夹不被碰 |
| 更新签名 | Windows 的更新包就是安装包本身：`update-tool sign` 用同一把 minisign 私钥签出 `-setup.exe.sig`，签名里带文件名（含版本号），`update.json` 的 Windows 两个键指向安装包和它的签名 | 工作流里签完立刻用公钥验一次 |
| 代码签名（Authenticode） | **作者 2026-11-20 定：不签，照 0.1**。不签时第一次运行 SmartScreen 会提示「Windows 已保护你的电脑」（点「更多信息」→「仍要运行」），发布说明里照 0.1 写一句；更新照样由 minisign 签名保证。要签得买代码签名证书，工作流里在「Sign the installer with the updater key」前面加一步 | 不签 |
| 实机验收 | 作者只有一台 Windows 11 ARM 虚拟机：开发身份的安装包从 `next` 工作流每次运行的产物里下（`windows-installer` 任务打的 `drifting-next-windows-arm64-<提交号>`，x64 的叫 `…-windows-x64-…`；`dist` 档，留 7 天），照 [m43-windows.md](modules/m43-windows.md) 的清单走。2026-11-21 监管会话先用脚本走了一遍（装、启动、单实例、深链接、通知区收起和唤回、原地更新），查出两处启动不了的问题并修了，见 m43 的「第一次在干净的 Windows 上装和启动」；修好的包还没重验，通知区、微软拼音、观感等要作者点 | **挡发布**（progress「等作者的事」第 3 条） |

## 作者定了的事（2026-11-20，「全部按照推荐做」）

| 事 | 定的 | 还差什么 |
| --- | --- | --- |
| Windows 签不签名（D10） | 不签，照 0.1。第一次运行 SmartScreen 会提示，发布说明里照 0.1 写一句；更新照样由 minisign 签名保证 | 写发布说明时带上那一句（第 4 步） |
| GPUI 的补丁 | 挂 `0001`（空闲时停掉显示链接，不挂的话窗口空闲时也有约 1% 的 CPU）。读屏和组字那几个不挂，等真实输入法验收再定 | 挂上了（2026-11-21，作者说 fork 由监管会话建）：公开 fork [chihumyum/zed](https://github.com/chihumyum/zed) 的标签 `v1.27.0-drifting.1`，`next/Cargo.toml` 三处改指它，macOS 上全套检查过了。没做的：空闲 CPU 没在安静的机器上重量（当时机器在用），数字仍是 2026-11-07 高负载下的参考值（约 0.7% 到约 0）；Windows 要等 CI。**这个 fork 是临时的**：上游在 `v1.28.1` 起自己做了空闲暂停（macOS 14 起），还修了 M5 上动画只有 30 帧的问题，GPUI 升上去以后补丁和 fork 都撤（[f4 的补丁台账](foundations/f4-editor.md#gpui-补丁台账)）。2026-11-21 试升到 `v1.29.3`：三处直接指向 Zed 的标签，不挂补丁；合不合进 `main`、在 0.2.0 之前还是之后，等作者定。2026-11-24 作者定「升并打开」：升到 `v1.29.3`、不再用 fork，同时在 macOS 上打开编辑器的「改完立刻画」（`v1.29.3` 照原节奏每次按键到显示慢约 19 ms，打开以后中位和升级前一样，[f4 文首](foundations/f4-editor.md)）；监管会话在安静的机器上重量、验过真实输入法再合。2026-12-25 GPUI 换成 crates.io 的 `=0.3.0`，仍不挂补丁 |
| 崩溃上报 | 开 | 2026-12-29 建了客户端项目 `drifting-desktop`（不记 IP、清洗敏感字段），`DRIFTING_SENTRY_DSN`、`SENTRY_ORG`、`SENTRY_PROJECT` 都填进了仓库变量。`SENTRY_AUTH_TOKEN`（上传符号用）作者当天放进了仓库的 `release` 环境；它好不好用要等第一次真的上传；上传的命令和还原 2026-12-30 用演练项目 `drifting-rehearsal` 在 Mac 上验过（开发身份的 `--dist` 包，崩一次，每帧都有函数名、文件和行号），Windows 的 `.pdb` 还没验。开之前在签名的正式包上验一次 ⌘Q（[f7 发版前第 4 条](foundations/f7-platform.md#发版前必须由作者做的事)） |
| 新版自己的文件夹名 | `cc.drifting.client.v2`，就用它。**发了 0.2.0 以后不能再改** | — |
| 老用户升级后第一次打开 | 找到旧书库就自己弹出现有的导入对话框，不加新界面和新文案 | 做了（[m10](modules/m10-import.md#第一次打开时自己弹出2026-11-20)）；正式身份的包上要在第 8 步看一眼 |
| 登录状态下导入的两句文案 | 照现在：「这个账号已经有书了，直接同步就行。」「文件夹里还有 N 个账号资料库没导入」 | 第一句 2026-12-28 改了（发版前测试指出它没说这台电脑上没同步出去的内容不会过来），新的话在 [m10](modules/m10-import.md#界面上的字) |
| 装 Xcode 的 Metal Toolchain | 装 | 装了、验过（「验证预编译着色器」） |
| 升级前先同步完（2026-11-23 定） | 发布说明里写一句「升级前先在每台设备上把 0.1 同步完」：一个账号只由一台设备导入，别的设备靠同步拿书（[m10「登录状态下导入」](modules/m10-import.md#登录状态下导入2026-11-20)），所以另一台设备上只在 0.1 里写过、还没同步上去的东西，升级以后带不过来 | 写发布说明时带上这一句（第 4 步） |
| 服务端「清空某个账号的新版同步数据」 | 做了，已部署 | 脚本在服务端仓库的 `main`（`dcd1570`），2026-12-25 随那次部署上了线，没在线上跑过，见下面「导坏了怎么重来」 |

更早定的：两个平台一起发（2026-11-20）。

### 导坏了怎么重来（服务端的清空脚本）

登录着的账号只能导一次：账号在新格式里有过东西（删掉的也算）就不再让导。第一次导坏了、而且已经传上去时，要先把这个账号在服务端的新版同步数据清空，才能重新导。

- **服务端**：`scripts/reset-loro-v2-account.ts`（服务端仓库，`docs/loro-sync-v2.md` 的「Operator reset」、`docs/production.md` 的「Resetting an account's loro-v2 sync」）。在 API 容器里跑，按邮箱或用户 id 选一个账号；默认只报告会删什么，加 `--yes` 才删。只动这个账号的新版同步数据（连删除记录一起），旧版（0.1）的同步数据、别的账号、账号本身都不动。运营台仍然只读，没有网页入口。
- **还留着旧书库的设备会自己停下。** 清空会给账号换一个重置代号，旧书库再来同步时收到 `STREAM_RESET`：不传、不收，本机的书不动，角上是「没能启动」。要在那台设备上接着用这个账号，得先丢掉它在本机的新版书库；退出登录不够，书库还留在磁盘上。
- **客户端没有做这件事的界面。** 开发版最简单：换一个 `--instance` 名字，就是一套全新的数据文件夹。正式版只能手动处理新版的数据文件夹，这条路没演练过；要对别人的账号用之前，先在开发版上完整走一遍。
- 第一个用到它的多半是作者自己试账号迁移的时候。

## 作者自己试迁移（开发身份的包，2026-11-21）

不用等正式包：开发身份的优化包可以直接拿 0.1 的资料库试导入，只读 0.1 的文件夹，装着的 0.1 不受影响。

1. 打包（在 `next/` 下）：`script/bundle-mac --dist --precompiled-shaders`，产物是 `next/target/bundle/Drifting Next.app`。2026-11-21 停下时那里放着 `490d8bf5` 的包；重新编译会覆盖它。
2. 先退出 0.1，再这样开（一个新的、不登录的本机库，可以反复导）：

   ```bash
   DRIFTING_PROFILE=migrate-trial-1 DRIFTING_APP_DATA_DIR="$HOME/Library/Application Support/cc.drifting.client" "next/target/bundle/Drifting Next.app/Contents/MacOS/drifting"
   ```

   开发版默认不看 0.1 的文件夹，所以要用 `DRIFTING_APP_DATA_DIR` 指过去；`DRIFTING_PROFILE` 换一个名字就是另一份全新的资料库（想重来就换名字）。
3. 第一次显示「全部项目」时导入列表会自己弹出来。作者的 0.1 资料库是账号库；不登录时走的是「导入到新库」，不占账号那一次机会。登录以后的那条路每个账号只能导一次，导坏了见上面「导坏了怎么重来」。
4. 导完值得看的：每一章的「历史快照」里有没有 0.1 的旧快照、Agent 栏「历史」里的「Drifting 0.1」、导入完成对话框里「有 N 处和旧版不完全一样」那一行、时间线、素材库、批注。

## 第一个带迁移的版本发布之前

- 资料库打不开那一页（[F6 的「资料库打不开时」](foundations/f6-shell.md#资料库打不开时2026-11-21作者定)）要给「升级后打不开」那种加上「从升级前的快照恢复」（存储层的 `Library::recovery_receipts`、`restore_from_receipt` 已经有了，作者 2026-11-21 定 0.2.0 先不给）。0.2.0 本身不带要升级的迁移，用不上它。

## 本机演练（2026-11-20）

在开发身份的 dist 包上，用一次性密钥和本地清单，把「打包 → 签更新包 → 写清单 → 查到 → 下载验签 → 换包」走了一遍：查到新版本、下载加验签约 0.1 秒，退出时换包 0.6 到 1.6 秒（机器很忙）；换完签名校验通过，旧包里多出来的东西清掉了。同版本、更旧的版本、旧包冒充新版本号、被改过一个字节的包、别的钥匙签的包，五种都拒绝，已装的包一点没动。数字和步骤见 [f7-platform.md 的「第五轮」](foundations/f7-platform.md#第五轮发布交接的工程准备)。

预编译着色器那一面 2026-11-20 装了 Metal Toolchain 以后补做了（见「验证预编译着色器」）。没在本机做、也做不了的：Developer ID 签名和公证、工作流真跑一遍、正式身份的程序真打开（会读写这台机器上正式版的数据）、Windows 的正式身份安装包和更新包演练（本机没有 Windows，只能在 CI 上打）。
