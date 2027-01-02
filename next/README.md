# next/：Rust + GPUI + Loro 重写工作区

计划见 [docs/rust-rewrite](../docs/rust-rewrite/README.md)，各路进度见 [progress.md](../docs/rust-rewrite/progress.md)，工程骨架的结论见 [P0-A](../docs/rust-rewrite/spikes/p0-a-skeleton.md)。

旧客户端（`src/`、`src-tauri/`、`crates/` 等）照旧维护，规则见仓库根目录的 `AGENTS.md`；这个工作区和旧代码互不依赖。

## 构建与运行

下面的命令都在 `next/` 里跑。工具链由 `rust-toolchain.toml` 指定（1.100.0），rustup 会自动装上。

```bash
cargo run -p drifting
```

- 第一次编译 GPUI 要几分钟；每个 worktree 有自己的 `next/target`。
- 开发构建只带行号级调试信息（`Cargo.toml` 的 `[profile.dev] debug = "line-tables-only"`）：崩溃栈和断点有文件名和行号，调试器看不到变量。要看变量就这一次带完整的：`CARGO_PROFILE_DEV_DEBUG=true cargo build -p drifting`。Cargo 不删旧产物，`next/target` 会越用越大，闲置的 worktree 由每三天一轮的清理任务清掉。
- 开发构建用 GPUI 的 `runtime_shaders`：Metal 着色器在启动时编译，不需要另装 Xcode 的 Metal Toolchain。它是 App 自己的默认特性 `runtime-shaders`，各 crate 的测试、示例和截图依赖各自要它；工作区那一行 `gpui_platform` 不开它，正式包才能用 `--no-default-features` 关掉。
- 目标平台是 macOS 和 Windows；Linux 没有验证过。

### 开发开关

都是环境变量，不设就是正常行为：

| 变量 | 作用 |
| --- | --- |
| `DRIFTING_LOG=<级别或目标>` | 日志级别，`tracing` 的写法（`debug`、`warn,dr_platform=trace`）。开发时打到 stderr，默认 `warn`；装好的版本写进日志文件（位置见 [F7](../docs/rust-rewrite/foundations/f7-platform.md#日志)），设了它也同时打到 stderr。GPUI 自己的报错（字体、着色器、窗口）只走日志 |
| `DRIFTING_LOG_FILE=1` | 开发时也写日志文件 |
| `DRIFTING_PROFILE=<名字>` | 开发版的数据、日志文件夹、钥匙串服务和单实例锁都加上这个名字，几个 worktree 的开发版互不干扰 |
| `DRIFTING_CRASH_REPORTS_IN_DEV=1` | 开发构建也发崩溃报告（还要构建时带 DSN，平时没有）；反馈也改走服务而不是邮件（还要有服务地址） |
| `DRIFTING_DEV_API_BASE_URL` | 开发构建的反馈发到这个服务，只认 `https://` 或本机 `http://127.0.0.1:<端口>`，用于对着本机服务验收；见 [m39-feedback.md](../docs/rust-rewrite/modules/m39-feedback.md) |
| `DRIFTING_DEV_UPDATE_MANIFEST`、`DRIFTING_DEV_UPDATER_PUBLIC_KEY` | 开发构建从测试清单更新（本地文件，或本机 `http://127.0.0.1:<端口>/…`），只用于自测；不设就不查更新。见 F7 文档和 `docs/rust-rewrite/modules/m42-update.md` |
| `DRIFTING_APPEARANCE=light\|dark` | 强制浅色或深色，不动系统设置。macOS 上设的是本应用自己的外观，和系统切换走同一条路 |
| `DRIFTING_DEV_PROBE=<文件>` | 把启动各阶段的时间和外观变化按 JSON 行追加到文件；`-` 表示写到 stderr |
| `DRIFTING_DEV_EXIT_AFTER_FIRST_FRAME=1` | 画完首帧就退出，给测启动时间用 |

```bash
DRIFTING_APPEARANCE=dark DRIFTING_DEV_PROBE=- cargo run -p drifting
```

macOS 上必须给 `gpui_platform` 开 `font-kit` 特性，不然窗口里一个字都不画（只在 `warn` 日志里说一句）。

## 打包（macOS）

```bash
script/bundle-mac
```

- 产物是 `target/bundle/Drifting Next.app`：release 构建，带 `Info.plist`、旧版的 `.icns` 和分层图标（`Assets.car`，要 Xcode 26 以上的 `actool`）。
- 加 `--open` 打包完就打开；加 `--debug` 打 dev 构建，快很多。
- 加 `--dmg` 再出一个不签名的 `.dmg`，加 `--archive` 再出更新包 `.app.tar.gz`。
- 加 `--dist` 打发出去的那种构建：`dist` 档案（release 加行号表），包里的可执行文件剥掉符号，符号留在包旁边的 `Drifting Next.app.dSYM`（给 Sentry 还原崩溃位置，不随包发）。Windows 是 `-BuildProfile dist`，符号是可执行文件旁边的 `drifting.pdb`。`release` 档案不变，照旧给基准测试用。
- bundle id 是开发用的 `cc.drifting.next.dev`，链接协议是 `drifting-next-dev:`，和装着的正式版互不干扰。
- `--release-identity` 打正式版身份（`Drifting.app`、`cc.drifting.client`、`drifting:`，旧版的钥匙串和数据文件夹），只给发布工作流用：要和 `--dist` 一起，版本号不能带 `-dev`，也不许 `--open`。**别在自己的 Mac 上打开这种包**，它会去读写正式版的数据。
- `--precompiled-shaders` 不带 App 的默认特性编（`--no-default-features`），着色器在编译时预编好；要先装 Xcode 的 Metal Toolchain（`xcodebuild -downloadComponent MetalToolchain`），编完用 `cargo xtask check-binary --precompiled-shaders <包里的 drifting>` 查。
- 签名、公证在发布工作流里（`.github/workflows/release-next.yml`）；签完以后用 `script/package-mac --dmg --archive <包>` 从签好的包重新出 `.dmg` 和更新包。整个发布顺序见 [release-handover.md](../docs/rust-rewrite/release-handover.md)。
- 不用开发者证书签名，只做 ad-hoc 签名（Apple 芯片要求改过的可执行文件至少有这个）。本机打的包双击就能开；从别处下载的副本会被 Gatekeeper 拦下。

Windows 安装包（NSIS，只能在 Windows 上打，要装 NSIS 3）：

```powershell
script/bundle-windows.ps1
```

安装位置、卸载项和协议与旧版 Tauri 安装器一致；`script/check-windows-installer.ps1` 是 CI 用的安装、升级、卸载检查，会改当前用户的注册表，别在自己用的机器上跑。

测启动时间（打开 5 次，每次画完首帧就退出）。机器忙的时候墙钟时间会成倍变长，结果里带着当时的负载：

```bash
script/measure-startup-mac --runs 5
```

## 检查

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo xtask check
```

`cargo xtask check` 是新工作区的门禁，一条命令跑完 14 道：

- 隐私与凭据、大文件；
- 退役产品、术语（构想 / Ideas；H1/H2/H3 只叫 H1/H2/H3）、设计系统令牌；
- 旧格式和退役命令（`cutover`）、已发布迁移的哈希；
- 许可证、依赖方向；
- 调试桥、热重载、正式版身份都不会默认打开；
- 测量证据；
- `cargo audit`。

`--list` 列出全部，`--only` / `--skip` 挑着跑（离线时 `--skip audit`）。漏洞审计要先装 `cargo install cargo-audit --version 0.22.2 --locked`。每一道查什么，见 [F8](../docs/rust-rewrite/foundations/f8-testkit.md#门禁cargo-xtask-check)。

CI 是 [`.github/workflows/next.yml`](../.github/workflows/next.yml)：

- **什么时候跑**：一轮要一个多小时，所以推送 `main` 不触发（作者 2026-12-31 定）。每天夜里（北京时间 3:17）在 `main` 上跑一次，`next/`、`docs/rust-rewrite/`、`next/` 还在引用的旧目录资源和这个工作流本身从上次检查以来都没变就跳过；发版前手动跑一轮，全过才发：`gh workflow run next.yml --ref main`。推送前在本机跑上面几项。`trial/<名字>` 分支推送就跑；
- **两个平台**：macOS 和 Windows 各一条，跑上面前三项和 `cargo build`。CI 里 Clippy 带 `--keep-going`、测试带 `--no-fail-fast`，一次报出所有失败的 crate 和测试，不停在第一个；
- **macOS 上再加**：`cargo xtask check`、仓库的公开边界检查，再打一次 dev 包；
- **安卓另一条**：在 Linux 上对安卓那部分跑 Clippy，打一次 release 包，再看包对不对（[phone-android.md](../docs/rust-rewrite/phone-android.md#检查)）。

## 测试数据、证据、基准

都在 `crates/dr-testkit`，做法见 [F8](../docs/rust-rewrite/foundations/f8-testkit.md)：

- **种子**：只用 `dr_testkit::seed`，预设 tiny / lite / heavy / showcase。样书在 `dr_testkit::samples`。不要另写随机语料。
- **证据**：契约类在测试里断言，不提交 JSON。测量类只在里程碑提交：

  ```bash
  cargo run --release -p dr-testkit --bin bench -- <套件> --milestone <里程碑>
  ```

  源码变了只报「过期」：

  ```bash
  cargo xtask evidence --check
  ```

- **崩溃试验**：`dr_testkit::crash`，示范在 `crates/dr-testkit/tests/crash_store.rs`。

## 开发实例与命令行

```bash
cargo xtask dev                                   # 按 worktree 设 DRIFTING_PROFILE 再启动
cargo xtask dev --instance two --print-config     # 同一 checkout 的第二个实例；只打印配置
cargo xtask dev --hot                             # 热重载：经 dx serve --hot-patch 起，界面代码存盘即换（要 dx 0.7.10）
cargo xtask ios --seed showcase                   # iPhone 应用：构建、装进模拟器、启动（docs/rust-rewrite/phone-ios.md）
script/bundle-android                             # 安卓应用：打一个调试签名的 APK（docs/rust-rewrite/phone-android.md）；--lint 只查代码
script/bundle-android --release-identity          # 安卓正式包，正式签名
script/release-ios                                # iPhone 正式包，签好名的 .ipa（docs/rust-rewrite/phone-ios.md）
cargo drifting workspace describe                  # F3 的命令和查询（--json 带 Schema）
cargo drifting workspace call chapter.list --library <目录> --input '{"book": "…"}'
cargo drifting workspace scenario 验收.json --library <目录> --yes   # 脚本化的一串调用
cargo drifting workspace scenario seed:lite --library <目录> --yes   # 写种子（seed-commands: 走命令）
cargo drifting workspace inspect --library <目录>  # 只读查看一个库
```

- **隔离**：在 linked worktree 里，每个 checkout 的开发版有自己的数据、日志、钥匙串服务和单实例锁。
- **离线改库**：要应用关着、先备份、加 `--yes`。查询和只读的场景在库的副本上跑，不用 `--yes`。

## 调试桥：照脚本操作真实窗口

开发版带上调试桥以后，Agent 会话或脚本能打开书和章、打字、按键、触发动作、按名字（无障碍树里的名字）点按钮和菜单、调 F3 的命令，读回稿纸上的文字、章首和要素页头、外壳的状态、设置和截图。正式包里没有它（`cargo xtask check` 的 `debug-bridge` 门禁、`cargo xtask check-binary`）。

```bash
cargo xtask dev --debug-bridge                    # 这个 worktree 的开发版，带调试桥
cargo drifting app state                          # 连上正在跑的那个（按 profile 找）
cargo drifting app book 慢钟                       # 从书架打开一本书
cargo drifting app open 第一章                     # 还有 type、key、dispatch、call、text、wait、screenshot、quit
cargo drifting app raw ui.press --params '{"label":"More actions"}'   # 按无障碍名字点（macOS）
cargo drifting app raw panel.answer --params '{"path":"/…/a.drifting"}'  # 下一个系统打开/存储面板答这个路径（再按应用的按钮）
cargo build -p drifting --features debug-bridge
cargo drifting workspace scenario crates/dr-cli/scenarios/writing-loop.json --app target/debug/drifting
                                                  # 阶段 2 写作闭环（打字、回车、⌘Z、换章、重开），在临时 profile 里跑完再删掉
                                                  # 同一目录下还有 M03 章首章末、M09 历史快照、M10 导入、M11 要素页、
                                                  # M18 批注、设置、M39 反馈对话框、M41 恢复备份和一本书导出再导入
```

方法表、场景的写法、被遮住的窗口和截图的细节见 [f8-testkit.md](../docs/rust-rewrite/foundations/f8-testkit.md)「调试桥」。

## 工作区约定

- **成员**：`Cargo.toml` 的 `members` 一行一个、按字母排，几路分支同时加 crate 也不冲突。
- **依赖**：新依赖加进 `[workspace.dependencies]`，至少钉到 minor（`"1.2"`，0.x 钉到 `"0.6"` 这一级）；成员里写 `xxx.workspace = true`。`Cargo.lock` 入库，检查和 CI 都带 `--locked`。
- **Loro** 精确钉 `=1.18.0`，升级单独做、单独验。
- **GPUI** 精确钉在 crates.io 的一个版本（现为 `=0.3.0`，决定 D1），不挂补丁。代码 2026-12-09 从 Zed 的仓库拆到了 [zed-industries/gpui](https://github.com/zed-industries/gpui)，crates.io 上的包就是从那里发的，标签是 `v0.3.0`。`gpui`、`gpui_platform`、`sum_tree`（包名是 `gpui_sum_tree`）三项一起改，来源也必须一样：两种来源混用会有两份 `gpui`，编得过却报 trait 不匹配。作者再决定挂补丁时，三项一起改指我们从 zed-industries/gpui 开的 fork 的标签 `v<版本>-drifting.<n>`，补丁文件仍以 `patches/gpui/` 里的为准（[patches/gpui/README.md](patches/gpui/README.md)）。
- **`[patch.crates-io]`** 现在是空的。依赖不会把自己的 `[patch]` 带给我们，GPUI 要不要补丁看它 README 的「Optional Dependency Patches」：0.3.0 列的四条只跟 Linux、网页端和 Windows 上的 `screen-capture` 特性有关，我们都用不到。
- **许可**：Zed 的 `editor`、`text`、`rope`、`ui`、`theme` 等是 GPL-3.0，不要抄；`gpui` 及其平台 crate、`gpui_sum_tree` 是 Apache-2.0，可以参考和依赖。

### 升级 GPUI

每月一次，单独一个分支：

1. 选 crates.io 上新的稳定版，读它的迁移说明（zed-industries/gpui 主干上的 `docs/src/reference/migrations.md`，标签里不一定有）和两个标签之间 `crates/` 的改动。不钉 `main`。
2. 没有挂着的补丁时，把 `gpui`、`gpui_platform`、`sum_tree` 的版本一起改掉。有挂着的补丁时，在 fork 里从新标签开一个分支 `drifting/<新标签>`，把 `patches/gpui/` 里挂着的补丁打上去（打不上就先改补丁文件；上游已经做了的就撤掉），打一个标签 `<新标签>-drifting.1` 推上去，三项改指它。再看一眼新版 README 的「Optional Dependency Patches」有没有我们用得到的。
3. 工具链对齐新标签的 `rust-toolchain.toml`（GPUI 不保证最低 Rust 版本，旧的多半编不过），同时改 `Cargo.toml` 的 `rust-version`、`next.yml` 和 `release-next.yml` 里的 `toolchain`。
4. 让 Cargo 重新解析（`cargo metadata`；锁文件里 `gpui*` 那 19 个包应当同一个版本，`gpui` 只有一份），然后跑全部检查、`script/bundle-mac --open` 看一眼窗口、标题栏、菜单和深浅色。
5. 重跑探针档基准（[benchmarks.md](../docs/rust-rewrite/benchmarks.md)），和升级前对比；输入法矩阵抽测。
6. 结论和踩到的坑记进提交说明。

## 目录

```text
next/
  Cargo.toml            虚拟工作区：成员、钉住的依赖
  rust-toolchain.toml   工具链
  .cargo/config.toml    别名：cargo xtask、cargo drifting
  app/drifting/         桌面的可执行程序：窗口、标题栏、菜单、单实例、MCP、更新
  app/drifting-ios/     iPhone 的可执行程序（cargo xtask ios）
  app/drifting-android/ 安卓的可执行程序（script/bundle-android）
  crates/dr-app/        三个程序一样的装配：开库、同步、挂界面、开发开关和探针
  crates/dr-cli/        F8：开发命令行（cargo drifting workspace …、cargo drifting app …）和验收场景
  crates/dr-debug-bridge/, crates/dr-debug-protocol/
                        F8：调试桥（只在 --features debug-bridge 的开发版里）和它的协议、客户端
  crates/dr-platform/   F7：身份与目录、日志、崩溃上报、钥匙串、深链接与单实例、自动更新、反馈与诊断摘要
  crates/dr-testkit/    F8：种子、样书、测量证据、崩溃试验台、基准
  xtask/                F8：门禁（cargo xtask check）和开发启动器（cargo xtask dev、cargo xtask ios）
  script/bundle-mac     打 .app，可选 .dmg 和更新包；--release-identity、--precompiled-shaders 给发布用
  script/package-mac    从打好（或签好）的 .app 出 .dmg 和更新包
  script/check-release  发布前查标签、版本号、发布说明和工作流
  script/bundle-windows.ps1, script/windows/drifting.nsi
                        Windows 安装包
  script/measure-startup-mac
                        测冷启动到首帧
```
