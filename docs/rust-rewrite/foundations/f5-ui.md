# F5 dr-ui：设计系统

## 2026-12-12 设计系统深化三波（Wave A / B / C）

- **Wave A（字号阶梯、深浅色洗色、默认滚动隔离与平色底绑定）**：
  - `TypeScale` 补齐 `micro` / `line_micro`（标准档 `12/16 px`）与 `title` / `line_title`（标准档 `20/26 px`）形成完整 7 档字号阶梯，全工作区 `next/crates/` 产品代码 117 处硬编码 `.type_px(<数字>)` 全部归零。
  - `Palette` 新增语义成功色 `success` 与 8 个按深浅色分别调校的洗色方法（`wash_subtle`、`wash_hover`、`wash_active`、`wash_accent`、`wash_accent_strong`、`wash_danger`、`wash_warning`、`wash_success`），替换各视图 110 余处手写悬停/状态 `.alpha(0.04..0.16)`。
  - 新增 `dr_ui::components::{scroll_y, scroll_x, scroll_both}`（默认内置 `on_scroll(|_, _, cx| cx.stop_propagation())`），全工作区 68 处未隔离 `overflow_*_scroll()` 全部归零；`paper` 新增 `flat_surface(ground, el)` 与 `slip_card(...)`，将「画平色底」与 `glass::surface(Ground::flat(...))` 绑定，并收拢 `dr-view-stats` 私有 `slip_card`。
  - `cargo xtask check` 的 `design-system` 门禁同步升级，全局零容忍禁止硬编码 `.type_px(<数字>)` 与未隔离 `.overflow_*_scroll()`（见 [F8](f8-testkit.md)）。
- **Wave B（共享骨架件与全量 `Density::Dense` 覆盖）**：
  - 新增 `dr_ui::components::chrome`（`BarHeader`、`SectionHeader::{Caption, Structure}`、`InlineEdit` 与捕获阶段外部点击失焦 `wrap_outside_blur`），在 `dr-shell`、`dr-view-timeline`、`dr-view-plot`、`dr-view-material`、`dr-view-review`、`dr-view-relations`、`dr-view-agent`、`dr-view-home`、`dr-view-templates` 统一采用。
  - 新增 `Density::dock() -> DockSpace`（标准/较密：`head_height 34/30`、`row_height 48/40`、`fill_row_height 76/64`、`cell_height 36/30`），补齐此前未响应「较密」的全部 7 个视图 crate（`dr-view-home`、`dr-view-timeline`、`dr-view-plot`、`dr-view-templates`、`dr-view-account`、`dr-view-history`、`dr-view-export`），全工作区 15 个主要视图 crate 全部支持 `Standard | Dense` 两档密度。
- **Wave C（共享图表/日历底件与活样张升级）**：
  - 新增 `dr_ui::charts`（`HEATMAP_WEEKS`、`ymd`/`day_number`/`day_of_number`/`weekday`/`heatmap_start`/`short_date`、`quartile_level`、`heat_level_color`、`paint_dashed_hline`/`paint_dashed_vline`）与 `dr_i18n::date::short_month`（九语种缩略月份），合并 `dr-view-stats` 与 `dr-view-shelf-art` 两处重复实现（净删 248 行）。
  - 升级 `dr-ui/examples/gallery`：顶栏新增 `标准 | 较密` 密度切换，令牌页展示 7 档 `TypeScale`、粗衬线/`tabular_nums`/`Role::Code` 与 8 档洗色，新增「纸与栏」展示页覆盖 `BarHeader`、`SectionHeader`、`InlineEdit`、`Button::text()`、`paper::slip_card`、`scroll_y`、`traces`、`sheet` 与 `dr_ui::charts`，离线 `--capture` 同步验证浅/深色与标准/较密渲染。

## 2026-12-12 设计系统第二波全量清零与浮层收口

- **全工作区零白名单清零**：清空 `next/xtask/src/gates/design_system.rs` 全部三份遗留 crate 白名单（非语法圆角、`raw_text_size`、`.border_1()`），全工作区 `next/crates/` 产品代码对 `.rounded(px(5|6|8|10|11|12|999))`、`.text_size(px(N))`、`.border(?:_[tblr])?_1()` 与 Tailwind 间距速记（`.gap_2()`、`.px_2()`、`.mt_0()` 等）全面归零；修复 `product_prefix` 仅截断行内 `#[cfg(test)] mod ... {` 块，避免漏检顶层外部 `#[cfg(test)] #[path = ...] mod tests;` 之后的产品代码（顺手清掉 `dr-view-history` 与 `dr-view-material` 中两处潜伏违规）。
- **浮层与非桌面表面 `glass::surface` 补齐**：为 `FindBar`、审阅撰写框、`dr-view-peek`、`dr-view-element-overview` 拖拽与浮卡、书架与主页模板预览、关系编辑区补齐 `glass::surface(Ground::flat(...))`，并统一底栏顶线与 `dr-view-timeline`/`dr-view-plot` 表头高度（`34 px`）和发丝线（`surface::HAIRLINE`）。
- **悬停卡防溢出与图片预览选择器**：`CardBody` 与 `CardAction` 补齐 `w_full().min_w_0()` 与水平溢出裁切，`dr-editor/src/link_card.rs` 补齐 `HOVER_CARD_PAD` 内边距与 `text::wrapped` 多行折行；`dr-view-page::custom` 提供共享 3 列图片缩略图网格选择器 `image_picker_menu`（`MenuWidth::Wide`、`94 px` 瓦片、`76 px` `ObjectFit::Contain` 完整预览），同时服务于自定义模块图片块与 `dr-view-elements` 类型化立绘/图片字段。

## 2026-12-11 设计系统收口与排版整理

- **文字按钮收敛（`Button::text()`）**：改为紧凑胶囊式交互（`.small()` 高 `24 px`、`scale.caption` 字号、`radius::SM` 圆角、悬停 5% 墨底且图标随 `group_hover` 加深），统一右侧临时编辑区头部（`Float / Open in a tab / Close`）、通知中心 `Clear` 与 Agent 面板头部文字操作。
- **等宽字体退场与等宽数字**：拆出 `Role::Code`（`Sarasa Mono SC`，仅保留给代码、快捷键、色值、URL/ID、编辑正文代码块与 `Font::Mono`）；`Role::Index` 切至 `Drifting Sans`，并新增 `DrStyled::tabular_nums()`（OpenType `tnum=1`，已内置于打包的 `Drifting Sans` 与 `Drifting Serif` 字体中），用于左右栏计数、统计、时间戳与进度数字。
- **`Drifting Serif Bold` 标题层级**：利用已打包的 `DriftingSerif-Bold.ttf`，将 `Role::Structure` + `weight::BOLD` 推广至对话框、浮层、设置页、独立页、右侧临时编辑区主标题，看板/素材库/审阅分区组头，以及作品主页和统计的大号数字（正文与列表行保持常规字重）。
- **共享令牌与抽屉底座**：新增 `Density::rail() -> RailSpace` 统一右栏和侧栏内边距与卡片节奏；新增 `Palette::warning`（浅/深色琥珀色）；抽出 `dr_ui::components::sheet`（`SideSheet`、`with_side_sheet`、`side_sheet_width`、`side_sheet_header`、`side_sheet_frame`、`SHEET_MIN_WIDTH`、`REVIEW_SHEET_MIN_WIDTH`），供 `dr-view-peek`、`dr-view-material` 与 `dr-view-review` 共享。
  - **抽屉只并排**（2026-12-23 作者：「那去掉浮动吧」）：看板、群岛、关系图、批注、素材库五处铺满视图的抽屉都占自己的一栏，不再盖住画布；「并排 / 浮动」按钮和 `SheetPlacement` 去掉。抽屉的宽是它的份额，不小于下限（条目和文件 560、批注 400），下限给画布留 300，和侧栏刚打开时一样宽，两边合起来不到 600 时各占一半（`side_sheet_width`，画布按同一个数排）。
  - **点的那一项留在原处**（`components/reflow.rs`）：画布变窄或变宽时卡片重排，`ReflowAnchor` 按抽屉打开的那张卡挪了多少去滚动，它在屏幕上的高度不变；没有打开的就按窗口里的第一张。双击的第二下可能落在别的卡片或抽屉上，`on_second_click` 让它仍然算在第一下点的那张上。
- **清理与门禁**：移除未使用的 `Chip`、`Push`、`TaskBox`、`Palette::surface` 及 `tokens::page::{HINTS_*, ACT_*}`；修复全部 `glass_box(...).opacity(...)` 违规；新增 `cargo xtask check` 的 `design-system` 门禁（见 [F8](f8-testkit.md)）。
- ~~下一波设计系统清扫清单~~：已于 2026-12-12 全部清零并收紧为零容忍门禁。

2026-11-07 起，分支 `claude/f5-ui-254e54`。代码在 `next/crates/dr-ui`，样张程序是它的 `examples/gallery`，截图在 [f5/](f5/)。第二个里程碑（同日）把 F6 外壳用底层件拼的几样收了进来：Panel Tab 用的推进版多选一、cell 的悬停环、数值滑块和数字框、图标按钮的读屏名字、能拖的药丸组。第三个里程碑（11-08）：单行输入的组字改用 F4 拆出来的共用 crate `gpui-ime`，失焦一律「清掉 + 让系统丢弃」；标签坞整个做成了组件 `TabDock`（小点长成药丸、其余药丸让位、拖离药丸行时原位收拢）。第四个里程碑（同日，main `15299820` 之后）给书架、作品主页和章节页出了三样：没有边框、字号字重跟着外面的字走的单行输入（`TextField::bare`），同样没有边框、自动换行、按内容长高的多行输入 `TextArea`（回车换段，或者对标题来说回车就是提交），悬停变危险色的图标按钮（`PanelIconButton::danger`）；还查了 GPUI 读屏树的缓存视图问题 G7，dr-ui 碰不到。第五轮（同日，main `1652a95e` 之后）：对话框的「点 ✕」和「点外面的雾」分成两个回调；界面文字有了按中文规则换行的文字元素 `text::wrapped`（「，」「。」不落行首）；章节页的章首章末（M03）做成了新 crate `dr-view-page`，见 [m03-page.md](../modules/m03-page.md)，dr-ui 为它加了页面的字号间距令牌 `tokens::page`、带图标的紧凑 cell、多行输入的「↓ 到底」事件。第六轮（同日，main `60d510a6` 之后，先合进了 F4e 第四批）：章节页接上 F4 的幕扉页数据和构想页；翻页叠化把进度交给页面（`PageTurn::with_level`）；带框的多行输入（`TextArea::framed`）；色标和取色器（`ColorSwatch`，点开系统自己的取色板，和旧版一样）；书架的封面、写作热力图和近 30 天砂条（M25）做成新 crate `dr-view-shelf-art`，见 [m25-shelf-art.md](../modules/m25-shelf-art.md)。第七轮（同日，main `2eb865fa` 之后）：界面语言的数字写法（分组、紧凑的「12.3万」）收成 `dr_i18n::number` 一份；字海、整窗等待、首次运行和导览（M24）做成新 crate `dr-view-sea`，内置样书做成新 crate `dr-samples`，见 [m24-sea.md](../modules/m24-sea.md)。

M15 旧模块收尾增加 `TextArea::wrap_punctuation()`：窄格会裁切行尾悬挂标点，因此可选择退到合法断点换行，保留完整字形，不做压缩。只有情节格子启用；普通多行框、`text::wrapped` 和正文默认行为不变。测量、绘制、光标及选区使用同一份断行结果，见 [M15 第四轮](../modules/m15-plot.md)。

## 内核 v5 · KB 左栏的键盘给组件加的口（2026-11-17）

**大白话。** 左栏的树能用键盘走了（任务书 KB，kernel-v5 第 15 节第 48 条），dr-ui 只加了几个口，原来用这些组件的地方一样都没变：

- **`SandCell::keyboard(bool)`**：键盘停在这一行时，那圈细玻璃环一直亮着、不流动（设计系统里「常驻选中」那一种：强度 1、内晕 1 倍、静止），指针停上去也不流；开着那一页的砂笔框照旧，两样能叠在同一行上。环用的就是这一行原来那块悬停玻璃，只是把它放进「选中」状态，所以减少动态效果时也一样。画出来的这一行带调试选择器 `{id}-keyboard`，测试照它读。
- **`Segmented::keyboard(Option<usize>)`**：键盘停在第几个选项上，那个选项上画一圈静止的细环（细环用 `cell::RING_RIM`），选中的那一个也画，叠在方块的玻璃边上（原型的 `.tabs .tb.kb`），所以进 Tab 行前后看得出来。选项带 `{id}-keyboard`、环带 `{id}-keyboard-ring` 的调试选择器。不传这个参数时 `Segmented` 和原来一样。左栏的 Tab 行用它。
- **`HoverCard::keys(Entity<CardKeys>)`**：键盘打开的卡（左栏一行按空格）。`CardKeys` 记着卡开没开、键盘在第几行、哪几行能停（什么都不做的行不能停）和卡自己的 `FocusHandle`；画卡的一方每次用 `set_rows`（每行一个 id、能不能停）告诉它，行有增减（「层级」打开以后多出「整书视图」）时键盘按 id 留在原来那一行；`at_id` 给出键盘那一行的 id（开卡的一方按 id 执行，不按下标）；`open_on(id)` 开卡时键盘就停在那一行（开关问完一句以后卡回来用）；`CardKeys::open` 开卡并把键盘交给卡，第一行亮着。卡开着时不管指针、一直开着，卡带键上下文 `DrHoverCardKeys`：↑↓（`hover_card::SelectPrevious` / `SelectNext`）一行一行走、跨过细线、到头停住；←→（`Stay`）不做事；回车（`Confirm`）和 Esc、空格（`Close`）往上交给开卡的那一方去执行这一行或关卡。键盘去了别处（点了别的地方、开了对话框），卡自己关上。按键表 `hover_card::key_bindings()` 由外壳绑。
- **`CardAction::keys(&Entity<CardKeys>, 第几行)`**：这样的卡里的一行只在键盘停在它上面时亮（和指针指着一样的流动环），指针移上来就把键盘挪过来，所以卡里同一时间只有一行亮着；「层级」那种勾着的行，键盘不在它上面时照旧是静止的环。调试选择器平时是 `{id}`，亮着是 `{id}-keyboard`。

## 轨道 2：输入取消与迟到消息（2026-11-09）

`TextField` 和 `TextArea` 已对齐 F4c 待协调 12、14：空无范围上屏只取消组字，不删选区；Windows 失活后的取消仍发往原窗口，先于 GPUI 失焦通知到来的输入由同步原生焦点查询拦下。每种框的三个输入入口都有模拟时序回归，正常带范围删除不受影响。平台实机边界及编辑器 macOS 同步改动见 [F4c 轨道 2](f4c-input.md#轨道-2输入对齐2026-11-09)。


## 轨道 2：数字格式收口（2026-11-09）

剩下两份实现已并到 `dr_i18n::number`：统计调用 `grouped_signed(i64, Locale)`，保留负号和九种语言的分组规则（含 `i64::MIN`）；外壳 `chapter_sort` 重新导出并调用 `compact_words(u64)`。后者保留旧侧栏的 `1.2k`／`2.0k`／`12k` 写法，不借去重改变既有显示；需要本地化紧凑总数仍用 `compact`。公共格式测试覆盖九种语言、整数边界、999／1000／9999／10000 和舍入临界值；原外壳单元测试继续覆盖调用方。


## 一句话

旧客户端的「砂笔 + 素玻璃」搬到了 GPUI 上，做成一个 crate：令牌、字体、两种材料、全部基础组件和三种共享过渡。外壳（F6）和以后所有界面都只从这里取东西，自己不写颜色、字号、时长，也不自己画玻璃。

- **玻璃**按决定 D2 用「遮盖」：GPU 铺上玻璃纹理，再用底色盖住中间，只留一圈边；流动只挪纹理。底下不是平色的地方自动退回均匀细线。
- **砂笔**图标和记号是内嵌在 SVG 里的白色位图，画的时候上色；选中时画出的砂笔框沿路径现画。
- **字体**是构建产物，不进 git：脚本从钉住版本的上游下载、校验、合成，放在被忽略的 `next/.cache/fonts`；正式包把它们拷进 `.app` 的 Resources。中文字形和拉丁字形在同一个字体文件里，界面上任何一个字都不靠系统回退。
- **不操作时一帧都不画**：所有动画都只在动的时候要下一帧，静下来就停。

## 怎么看

在 `next/` 里。第一次先生成字体（要 Python 3 和 fontTools 4.60.1，下载约 95 MB，在这台机器上要 2–5 分钟；之后不用再跑，除非 `provenance.json` 变了）：

```bash
python3 -m pip install fonttools==4.60.1
```

```bash
python3 crates/dr-ui/script/build-fonts.py
```

然后：

```bash
cargo run -p dr-ui --example gallery
```

缺字体时样张不开窗口，直接在终端里说该跑哪条命令、找过哪些位置。

- 顶上一行切换页面（令牌 / 控件 / 输入 / 浮层 / 砂笔 / 过渡）和外观（浅 / 深）。外观是程序里强制切换的，不改系统设置。
- 控件页右边把同一组玻璃固定在静止、悬停、按下、选中四种状态并排摆着（左边无色、右边故事线颜色），方便对照；下面是设置里的四个数值（字号、行距、段间距、纸张宽度，范围照外壳的设置注册表）和一行停用的，滑块和数字框联动。左边的控件都能真按。
- 输入页左边是作品主页的头：书名就是一个无边框单行输入，点进去原地改；下面的本书简介是无边框多行输入，两段。右边是章节页的头：标题是会换行的多行输入（回车不换行），下面是空着的梗概（显示占位字），再下面是正文第一段。左下角是一张书卡的角落，指着字纸篓它变成危险色。
- 浮层页的「⋯」开关一个真正浮起的菜单，「林岚」那一行停 220 ms 出悬停卡，「删除这本书…」打开对话框，「通知」让通知药丸淡入淡出。
- 砂笔页的几行是 `SandCell`：指着出一圈取自身颜色的流动细玻璃，点一行，砂笔框从记号旁起笔画一圈；「未归属」打不开，没有环。「换一组」让读数滑到新长度。
- 过渡页：药丸可以拖着换位置，其余药丸按弹簧让出空位，拖到离药丸行一行高以外时它原来的位置收拢（第六章是预览：空心记号）。左边三个圆钮翻页，右边是侧栏的 Panel Tab：方块跟着面板一起推进，再点一次当前的标签收起面板。最下面是标签坞：平时一排砂笔记号（分屏标签是并排两个，类型变化处空得宽些，打开的那个大一号），指上去每个记号原地长成药丸，离开 260 ms 后收回；药丸同样能拖着换位。

截图和测量都在离屏模式下跑，不弹窗口，也不需要录屏权限（截完用 `crates/dr-ui/script/shrink-pngs.py <目录>` 压成 256 色，约原来的五分之一）：

```bash
cargo run -p dr-ui --features capture --example gallery -- --capture <目录>
```

```bash
cargo run --release -p dr-ui --features capture --example gallery -- --bench <文件.json>
```

## 截图

都是 2 倍像素、压成了 256 色（24 张共 1.5 MB，最大一张 104 KB），内容全是合成的。截图时时钟停住，所以流动和转圈停在某一刻；「过渡进行中」两张是触发后 140 ms（砂笔框是 260 ms）的那一帧；控件页截图时指针停在「字号」的圆钮上，所以它周围有一圈圆玻璃；输入页截图时章节标题正在组字（行尾带下划线的 deng ta，光标在它后面），指针停在书卡的字纸篓上。

256 色的调色板用八叉树取，不用中位切分：上一轮用中位切分，调色板几乎全花在桌面和稿纸的灰上，几像素宽的故事线颜色（紫、绿、黄）被并成了同一种蓝，第一个里程碑截图里的章节记号和筛选片颜色是错的，第二个里程碑全部重截过。第三个里程碑只重截了过渡页（多了标签坞，药丸拖离行时会收拢）。第四个里程碑全部重截：顶上多了「输入」一页，每张的页面切换行都变了；页面本身除了新的输入页没有改动。第五轮只重截了浮层页和对话框（悬停卡摘要、对话框副标题改按中文规则换行，摘要末尾的「。」现在悬挂在「旧港」后面，不再单独落到下一行），别的页面沿用。第六轮只重截了输入页：左边多了带框的多行输入，右下多了三个色标（故事线的短横、类目的折角、写出值的砂笔团）。

| 页面 | 浅色 | 深色 |
| --- | --- | --- |
| 令牌 | [tokens-light](f5/tokens-light.png) | [tokens-dark](f5/tokens-dark.png) |
| 控件 | [controls-light](f5/controls-light.png) | [controls-dark](f5/controls-dark.png) |
| 输入（无边框的单行和多行输入、标题组字中、悬停变危险色的字纸篓） | [inputs-light](f5/inputs-light.png) | [inputs-dark](f5/inputs-dark.png) |
| 浮层（菜单、悬停卡、空状态、加载、通知） | [floating-light](f5/floating-light.png) | [floating-dark](f5/floating-dark.png) |
| 对话框 | [dialog-light](f5/dialog-light.png) | [dialog-dark](f5/dialog-dark.png) |
| 砂笔（图标、记号、读数） | [sand-light](f5/sand-light.png) | [sand-dark](f5/sand-dark.png) |
| 砂笔框画到一半 | [sand-drawing-light](f5/sand-drawing-light.png) | [sand-drawing-dark](f5/sand-drawing-dark.png) |
| 过渡 | [motion-light](f5/motion-light.png) | [motion-dark](f5/motion-dark.png) |
| 过渡进行中（翻页、药丸的水波、推进） | [motion-midway-light](f5/motion-midway-light.png) | [motion-midway-dark](f5/motion-midway-dark.png) |
| 拿在手里的药丸（拿起 150 ms 后，副本还在追指针；拿到行外一行高以上，它原来的位置正在收拢） | [motion-drag-light](f5/motion-drag-light.png) | [motion-drag-dark](f5/motion-drag-dark.png) |
| 标签坞长出药丸（指上去 120 ms：玻璃快长到宽度，字还没出来，记号在玻璃下散开） | [motion-dock-grow-light](f5/motion-dock-grow-light.png) | [motion-dock-grow-dark](f5/motion-dock-grow-dark.png) |
| 标签坞里拖着第三章越过两颗（150 ms，那两颗正按弹簧往左让位） | [motion-dock-reorder-light](f5/motion-dock-reorder-light.png) | [motion-dock-reorder-dark](f5/motion-dock-reorder-dark.png) |

## 用法

```rust
gpui_platform::application()
    .with_assets(dr_ui::Assets::new())            // 图标、砂笔、玻璃纹理
    .run(|cx| {
        dr_ui::init(cx)?;                         // 注册字体、主题设置、单行和多行输入的快捷键；缺字体时返回错误
        dr_ui::theme::force_appearance(None, cx); // None = 跟随窗口（系统）
        // …
    });
```

- 应用自己的资源用 `Assets::with_fallback(自己的 AssetSource)` 接在后面。
- `init` 找不到字体时返回 `fonts::FontsMissing`，它的文字就是给人看的说明（跑哪条命令、找过哪里），应用应当显示它并停下，而不是带着系统字体继续。
- 视图里取主题：`let t = dr_ui::Theme::of(window, cx);`，然后 `t.palette.ink(2)`、`t.scale.body`。
- 谁画了一块平色，谁就声明它：`glass::surface(Ground::flat(p.page), div().bg(p.page.solid())…)`。里面所有玻璃和砂笔自动知道自己的底色。

## 组件清单

都在 `dr_ui::components`，除了 `TextField` 和 `TextArea` 是实体（`dr_ui::input`），其余都是 `RenderOnce`，拿 id 和几个参数就能用；需要记住状态的（玻璃三态、开关的滑动、水波、悬停卡的计时）各自存在 GPUI 的 keyed state 里，调用方不用管。

| 组件 | 材料与样子 | API 要点 |
| --- | --- | --- |
| `Button` | 主按钮：常驻强调色选中玻璃、强调色字，不填色；次按钮：静止细线；文字按钮：无玻璃，悬停加深字；危险：危险色细线和字。`.truncate()` 的放不下时让出宽度、字收成「…」（作品主页「继续写」下面的页名，UP 2026-11-17，只加不改） | `Button::new(id, 文字).primary()/.text()/.danger().icon(Icon).small().busy(bool).disabled(bool).full_width().truncate().on_click(…)` |
| `IconButton` | 圆形玻璃，28 px、图标 16 px；单独放有静止细线，放在长药丸里静止时看不见，浮起时垫不透明稿纸色 | `.in_tray()/.floating()/.selected(bool)/.tone(Tone::Accent)/.disabled(bool).label(文字)`；`label` 只给读屏软件（无障碍树里是叫这个名字的按钮），不画出来 |
| `PanelIconButton` | 面板 header 的朴素图标按钮：无玻璃，悬停时图标加深并垫一层墨色薄底；危险的（书卡上的字纸篓）平时一样，悬停时图标变危险色、薄底也是危险色 | `.accent()` 给「新建」，`.danger()` 给删除，`.label(文字)` 同上 |
| `Switch` | 胶囊玻璃轨道：关时一条细线，开时整条晕上静止的强调色玻璃；圆钮是稿纸色（深色为浅墨），不沾色，180 ms 滑过去 | `Switch::new(id, on).on_change(\|on, w, cx\| …).tint(颜色).disabled(bool)` |
| `ScopeToggle` | 一个永远不变的词，直角；关时细线，开时选中玻璃 | `ScopeToggle::new(id, "当前", on).on_change(…).disabled(bool)` |
| `Chip` | 一组各自独立的开关：等宽字、2 px 圆角，名字前一道故事线砂笔短横（关着时淡到 35%），后面是数量；数量为 0 时字和线都淡一半 | `Chip::new(id, 名字, on).color(颜色).count(n).on_change(…)` |
| `Segmented`（多选一，旧版的 `GlassSlider`） | 并排几个字，底下一块无圆角的玻璃方块（不透明稿纸底 + 选中玻璃），换选时沿 520 ms 的弹簧滑过去，纹理随滑过的距离流动。侧栏的 Panel Tab 是同一块方块：走 265 ms 的重冰推进，点当前的标签也回调（收起这一半），字用结构字、`label` 字号；2026-12-04 作者定：左栏项目 Tab 的方块也走这条推进（原来是 520 ms 的弹簧），两栏都用 `.panel_tabs()`。`.keyboard(Some(i))` 是键盘停在第 i 个上（左栏 Tab 行，KB）。`.reveal_in(滚动句柄)`：这排字放在一截能横着滚的行里时，第一次画出来立刻露出选中的那个（离边 8 px），之后每次换选（点、键盘、调用方改）沿 `motion::wave::duration` 的 `EASE_OUT` 曲线平滑滚入（同时按滚动增量补偿玻璃波起点，减少动态时瞬切，用户手动滚动立即让位取消，2026-12-13） | `Segmented::new(id, ["全部","批注","TODO"], i).on_change(…).disabled(bool)`；Panel Tab 加 `.panel_tabs().report_selected().text_size(scale.label)`（`panel_tabs()` = `.motion(motion::PUSH).font(Role::Structure)`） |
| `PillGroup`（药丸组） | 玻璃药丸，边是记号的颜色：静止细线、悬停流动，选中的那颗晕一圈，字是结构字，选中墨 1、别的墨 2、预览墨 3。底下垫着所在的底色（`.ground(…)`，不给就是桌面色），八成五不透明（`PILL_COVER`；先定的九成六，作者 2026-12-27：「顶部药丸的不透明度设的太高了，降一点」），底下滚过去的字透出一点，不搅进名字里。换选中时，晕像一道水从旧药丸推到新药丸，隔得远的久一点（`motion::wave::PILLS`）；拖动换序不算换选中。颜色和水波去掉过一天，作者 2026-12-27：「看起来有点单调，是不是可以把颜色也加回来？……把波动也加回来吧。改为让移动端底部的药丸对齐桌面端吧」。自己画药丸的行（手机脚下）用同一道水波：`PillWave::between(id, 每颗是谁, 选中第几颗, 滚动, w, cx)`，再给每颗加 `.child(wave.over(i, spec, p))`。手机上尺寸用 `touch::pill`，和脚下那一行同一份。药丸能拖：手里是一份静止的副本（稿纸底、选中玻璃、不加阴影），按刚度 150 的临界阻尼弹簧略落后地跟着指针、不越过它；在行上时其余药丸按同一条弹簧让出它会落下的空位（它的前缘越过下一格的一半就算过去，宽的分屏标签也能越过窄的）；拿到离行一行高以外，它原来的位置收拢、两边接上，在这之间晃不动；松手时每颗药丸从显示的位置弹进新位置，手里那颗从副本所在处弹回。拖动换序后选中跟着那颗药丸走 | `PillGroup::new(id, vec![Pill::new("第一章").mark(Kind, 颜色).preview(b).loading(b).key(…).content(…)], i).on_change(…).draggable(\|i\| 载荷, \|载荷, 落到第几位, w, cx\| …).map_pill(\|i, pill, 元素\| 元素.on_mouse_up(…))`。落在药丸行上才回调，给的是它让出空位的那一位（落回原位不回调）；载荷是 GPUI 的拖动值，稿纸左右半边这类别处的落点用 `on_drop::<载荷>` 照样接得到，那时药丸弹回原位、组不回调。`map_pill` 给每颗药丸加组件自己不管的事件（双击固定预览、中键关闭），可以调用几次，每次叠在前面的后面（2026-12-06 以前后加的会替换先加的，外壳的双击顶掉了 `TabDock` 自己的「当前那颗滚进来」）；`.on_lift(\|拿起, w, cx\| …)` 在拿起和松手时各告诉一次。`Pill::out_of(图标, t)`：这颗正从圆按钮长出来，`t` 从 0（就是那颗圆按钮）到 1（整颗药丸），由调用方推进（Agent 面板的「＋」，2026-12-25） |
| `TabDock`（标签坞） | 平时一排砂笔记号，一页一个（分屏标签两个挨着，看得见的地方只隔 3 px，两边比单独的记号各多空 4 px；作者 2026-12-29：「让他们的记号靠近一点。和其他单独的药丸区分」），类型变化处多空 8 px；打开的那页是一颗小药丸，带名字，22 px 高、字小两号（作者 2026-12-27：「保留当前打开的Entry药丸，只让其他药丸变成记号……当前药丸也应该缩小，里面的文字也应该缩小」；先前是大一号的记号）；页面准备超过 240 ms 的记号外面一圈小小的流动玻璃。指上去、调用方要它开着（`.open(b)`）、或自己的药丸在手里时，每个记号原地长成玻璃药丸（240 ms：玻璃从记号的 20 px 宽长到自己的宽度，字在 45% 以后才淡入，记号在玻璃下放大散开），打开的那颗长回 28 px 高；离开后等 260 ms，照原路收回去（外壳用 `.on_hover(…)` 听到指针来了就一直要它开着，所以那里不收，见 [f6](f6-shell.md)），半路又指上去就从半路长回来。`+` 由调用方给，只在打开时出现，不随药丸滚动；药丸放不下时从它底下穿过去（`PillRow`）。药丸就是 `PillGroup`：样子、拖动、让位、收拢、落位都一样 | `TabDock::new(id, vec![DockTab::new(Pill…)], 打开的那个).open(b).ground(底色).trailing(\|w, cx\| 加号).on_change(…).on_hover(…).draggable(…).map_pill(…)`；分屏标签 `DockTab::new(pill).marks([DockMark::new(Kind, 颜色).hollow(b), …], 焦点在哪一半)`。2026-12-06 起：打开的那颗药丸自己滚进看得见的地方（展开时、换了打开的标签时、预览原位换成另一页时；长开的那一段里一直跟着；已经开着时滑过去，2026-12-27，`RowGlide`：340 ms，和药丸长开同一条曲线，手一碰就让开）；在坞上的左键按下只归坞，坞下面的东西（外壳拖窗口的带子）听不到。药丸那一截的调试选择器是 `<id>-scroll` |
| `PillRow`（一行药丸和两头的圆按钮） | 圆按钮不动，药丸横着滚，滚到两头从圆按钮底下穿过去（作者 2026-12-25：「两侧的圆形按钮都有一个方形的背景，导致横向滚动的药丸被直边裁切，而不是和圆形按钮重叠交叠」）。滚动的那一截止在圆按钮的正中，圆在那里和药丸一样高，直边正好藏在圆后面。底下有药丸时圆按钮垫一层圆的桌面色，没有时照旧透明。没有圆按钮的那一头，还有药丸时淡出 20 px，不是直边。圆垫的颜色就是这一行的底色（`.ground(…)`）。药丸被盖住的那一截不认指针：指着、点着的只是按钮。`TabDock` 和铺满的 Agent 面板都用它 | `PillRow::new(id, &滚动, 药丸组).leading(Some(按钮)).trailing(Some(按钮)).before(第一颗前面一起滚走的空)`；让一颗露出来用 `reveal_pill(&滚动, 它的位置, 有没有前面的按钮, 有没有后面的按钮)`，露到不被按钮盖住为止。测试 `tests/pill_row.rs` |
| `reorder::glide`（让位滑动） | 不画任何东西：一行里先后变了的东西，从刚才显示的地方沿拖药丸的那条弹簧（520 ms）滑进新位置。只有调用方说「排列变了」才滑，整行跟着栏一起挪时不滑；也能从调用方给的一个点开始滑（松手时手里那份所在处）；减少动态效果时直接到位 | `let s = reorder::use_glide(id, window, cx); reorder::glide(s, 排列的版本号, 元素).from(起点)`；左栏管理 Tab 时的 Tab 行用（2026-12-03，只加不改） |
| `SandCell`（列表 cell） | 侧栏的章节、要素、故事线，统计的跳转行，时间线泳道名：不垫底；指着时沿四边出一圈发丝流动玻璃（取自身颜色与无色玻璃各半），没有按下态；选中时环退去，砂笔从记号旁起笔绕它画一圈；打不开的行没有环。`.keyboard(b)` 是键盘停在这一行：环一直亮、不流动，和砂笔框能同时在（KB）。`.dense()` 是一小列动作里的一行（章末 ⁂ 的菜单）：22 px、等宽字、墨 3，宽度跟着字。`.lead(元素)` 把自己的东西放在最前面（素材库的展开箭头和图标、缩略图），`.subline(文字)` 在名字下面加一行淡字（素材的开头几个字或类型），行高跟着变（M19） | `SandCell::new(id, 名字).mark(Kind).color(颜色).hollow(b).font(Role::Structure).selected(b).disabled(b).on_click(\|e, w, cx\| …)`，后面还能 `.child(…)` 放数量这类尾巴；`e.click_count()` 分单击、双击；动作行用 `.icon(Icon).dense()` |
| `Range`（数值滑块，旧版的 `GlassRange`） | 1 px 发丝轨，走过的部分是 2 px 墨线；圆钮就是 Switch 的圆钮；指着、拖着、键盘焦点在上面时，圆钮周围晕出一圈 24 px 的圆形玻璃并流动，拖住时加深。点轨道任一处跳过去、拖着走（拖出轨道两端停在端点）；方向键一格、Page Up / Down 十分之一、Home / End 到头。读屏软件看到的是带值和上下限的滑块，能增减 | `Range::new(id, 值, 最小, 最大).step(0.05).label(名字).wide().on_change(\|值, w, cx\| …).disabled(b)`，回调的值已经落在格上 |
| `NumberField`（数字框） | 滑块旁边的小号等宽单行输入框，单位作为读数写在框尾，框里上下两枚平面细笔折微调；停用时连同笔折一起停用 | `NumberField::new(id, 值, 最小, 最大).decimals(2).unit("px").label(名字).on_change(…).disabled(b)`。打字时只有在范围内的数才立即预览；回车或离开时越界的收回到端点、不是数就恢复原值；↑↓ 和笔折按最后一位（整数为 1）加减 |
| `Select`（下拉） | 触发器是一块单行输入框：当前项的记号、名字、末尾一笔折；展开是菜单外壳的列表，与触发器同宽、不窄于 240，当前项中等字重带勾。选项只是词的（字段值、字段类型、层级表）不带记号：触发器只有名字和那一笔折，列表行只有字（UP 2026-11-17，只加不改）。打开以后键盘归它：上下、Home、End 换一行，回车选，Esc 只收起列表；多于八项的上面有一格搜索，没有找到写一行。打开时停在选中的那一项。名字太长截在它那一格里（2026-12-28） | `Select::new(id, vec![Choice::new(图标或记号, 名字)], i).on_change(…).disabled(bool)`；不带记号的选项 `Choice::plain(名字)`，一个下拉里要么都带、要么都不带 |
| `Menu` / `MenuItem` | 桌面色不透明底、16 px 圆角、静止细玻璃边、浮起投影；宽 240 / 320 / 420；每行左图标右文字，悬停时这一行沿自己的圆角流出发丝玻璃环，字色不变；分组用 0.5 px 发丝线 | `Menu::new(id).width(MenuWidth::Wide).item(MenuItem::new(id, 图标, 文字).checked(b).danger()).separator(&t).section("写作状态", &t)` |
| `HoverCard` / `CardBody` / `CardAction` | 停 220 ms 出卡，离开有 220 ms 宽限；点对象、所在列表滚动都收起；卡宽 248、一个字号、只有标题加粗；能按的东西在卡底部一行一个，危险项在最后一节；`.beside()` 贴在对象旁边（侧栏里的卡用，F4d 第四轮）；`CardBody::quote(字, 附注)` 是一张稿纸色小纸条上的一段原文（旧版 `.hover-card__quote`）；`CardBody::untitled(id)` 是没有标题的卡，只有一句话和下面的行；`.pressable(名字)` 让只是几个字的对象按一下就出卡（鼠标、Enter / 空格、读屏的「按下」），点别处或 Esc 收起，它在无障碍树里是名为「名字」的按钮（同意条款那一行的「相关条款」，2026-11-13）；`.keys(CardKeys)` 是键盘打开、键盘走的卡，行用 `CardAction::keys(&keys, 第几行)`（KB，见上面「KB 左栏的键盘给组件加的口」） | `HoverCard::new(id, 对象元素, \|w, cx\| CardBody::new(id, 标题).mark(…).count(…).summary(…).section(vec![CardAction…]))` |
| `overlay::float` / `Dialog` | 只有一个浮层层、一个定位函数（见下面的「浮层」）；对话框是直角桌面色、半像素墨线加投影，背后蒙一层桌面色薄雾 | `overlay::float(Place, Layer, 元素)`；`Dialog::new(id, 标题).eyebrow(…).subtitle(…).body(…).action(…).on_close(…).on_mist(…)`。`on_close` 是右上角的 ✕（给了才有 ✕）；点雾默认和 ✕ 一样，给了 `on_mist` 就改走它（写了一半的话时不关：`.on_mist(\|w, cx\| if 没写字 { 关 })`；`\|_, _\| {}` 让雾不响应） |
| `NotificationPill` | 浮在工作上的一张不透明稿纸色小片，静止细玻璃线、小圆角；160 ms 上移 3 px 浮入，离开整块淡出 | `NotificationPill::new(id, 文字).icon(Icon).danger().action(Button).shown(bool)` |
| `EmptyState` | 一句平实的话（次级墨、居中、不斜体），上面是缺的那类东西的空心记号或这个地方的淡图标，下面可跟一个文字按钮和「从哪里开始」的快捷键行 | `EmptyState::new(id, 话).mark(Kind)/.icon(Icon).action(Button).hint(动作, 快捷键)` |
| `Loading` / `Progress` | 缺角圆相 0.9 s 一圈，等待超过 240 ms 才出现、再 0.16 s 淡入；块级 20 px 字在下，行内 14 px；进度是 1 px 轨道加 2 px 强调色填充，不知道总量时一小段来回走 | `Loading::new(id).inline().label(…)`；`Progress::new(Some(0.6) / None)` |
| `TextField`（单行输入） | 稿纸色片加静止细玻璃线，悬停流动，光标在里面时是静止的选中玻璃；搜索框前有搜索图标、框尾有等宽读数。`.bare()` 是无边框的：没有玻璃、底色、内边距和自己的高度，字体、字号、字重、行高、颜色都用外面的字的，放在页面上和旁边的字一模一样，只有光标、选区和占位字（墨 4）是自己的 | `cx.new(\|cx\| TextField::new(id, window, cx).placeholder(…).icon(Icon::Search))`，订阅 `FieldEvent::{Changed, Submitted, Cancelled, Blurred}`；原地改书名：`TextField::new(id, window, cx).bare().with_text(书名)`，外面包一层定好字体字号的 `div`；`select_all_text(cx)` 全选 |
| `TextArea`（多行输入） | 无边框，规则同 `.bare()` 的单行输入：字体字号颜色都跟外面；按自己的宽度自动换行，一行一行长高。断行用编辑器同一套中文规则（`prose-linebreak`：「。」和后引号不落行首、英文单词不拆、放不下的标点悬挂在行尾）。`.framed(行数)` 是带框的（旧版 `ui-field--area`）：和单行框一样的稿纸片加静止细玻璃线，光标在里面时是选中玻璃，内边距 8 × 12、圆角 16、界面正文字，至少几行高、随字长高，点框的内边距也进框 | `TextArea::new(id, window, cx).placeholder(…).with_text(…)`，事件同上；`.submit_on_enter()` 给会换行的标题：回车就是提交，粘贴和输入法送来的换行变成空格。⌘↵ / Ctrl+Enter 两种都提交，Esc 取消；`rows()` 是上一次排出来几行，`select_all_text(cx)` 全选；另一种事件 `AreaEvent::PastEnd`：光标已经在最后时再按 ↓（章节标题借它进正文）；表单的梗概 `.framed(3.0)`，本书简介 `.framed(4.0)` |
| 砂笔小控件 `traces`（条目页的字段，r1204） | 画成砂笔的痕迹，没有框；指针指上去才出一圈玻璃（`Kind::Hidden`）；选中靠形状不靠颜色。`Seal` 开关是 20 px 方印，关空心、开实心；`Choices` 单选把词都写出来，选中的后面一个砂笔圈，再按圈着的就清掉；`Ticks` 多选，选中的词前面一个勾；`Leaf` 日期是 92 宽的日历小纸（年·月、大号日、星期几），没有日期时是一张空的；`Traced` 条目引用是记号加衬线名字、下面一道砂笔线；`Mount` 图片是 112×140 的卡纸框；`TaskBox` 清单的任务框；`AddMark` 一个小「＋」 | `Seal::new(id, on, 名字).on_change(…)`；`Choices::new(id, 词, Some(i)).on_pick(\|Option<usize>, w, cx\| …)`；`Ticks::new(id, vec![(词, 选没选)]).on_toggle(\|i, on, w, cx\| …)`；`Leaf::new(id, Some(LeafDay{…})).on_press(…)`；`Traced::new(id, 名字).mark(Kind, 颜色).on_press(…)`；`Mount::new(id).picture(元素).on_press(…)`；`TaskBox::new(id, done, 名字).on_change(…)`。调试选择器：`{id}-on/-off`、`{id}-option-{i}`（`-chosen`、`-ticked`）、`{id}-day/-blank`、`{id}-picture/-empty`、`{id}-done/-todo` |
| 纸 `paper`（条目页的白纸和纸片，r1204） | `sheet` 是抬起来的白纸：页面色、带页面的投影（`sheet_shadow`，一道边加一层落影）、内边距左右 0、上下 32/32（2026-12-06，以前 40/40/44；字离纸边的 40 是编辑器的页边距）、地是页面色；`slip` 是桌面上的纸片：稿纸色、0.5 发丝线、圆角 2、内边距 16/18、没有投影；`narrow` 把一样东西缩成纸片的宽（白纸的 0.8，`SLIP_SHARE`）居中；`label` 是纸上方桌面上的模块名（结构字 15/20、墨 3）。作品主页（H 路）也用纸片 | `paper::sheet(id, &theme, 元素)`、`paper::slip(id, &theme, 元素)`（都返回带地的 `GroundScope`）；`paper::slip_box(id, &palette)` 只要纸片的盒子；`paper::narrow(元素)`；`paper::label(名字, &theme)`；常量 `STACK_GAP` 18、`LABEL_GAP` 7、`SLIP_GAP` 12；`SHEET_REACH` 32 是放白纸的滚动层两边伸出去给落影留的地方（GPUI 竖着滚的元素左右也裁；2026-12-06 起列本身和白纸一样宽，伸出去的那截在白纸贴边时被中间一栏裁掉） |
| `ColorSwatch`（色标与取色器，旧版的 `ColorPicker`） | 28 px 的圆形玻璃里一团这个颜色的砂笔（或这类东西自己的记号：故事线的短横、类目的折角），可以在旁边用等宽字写出 `#RRGGBB`。点一下打开系统自己的取色板，和旧版的 `<input type=color>` 一样：macOS 是共享的颜色面板（色轮、滑块、调色板；不关、拖着时颜色跟着变），Windows 是系统的颜色对话框 | `ColorSwatch::new(id, 颜色).mark(Kind::Storyline).label(读屏名).show_value().on_pick(\|颜色, w, cx\| …)`；存的时候用 `components::color::hex(颜色)`（`#rrggbb`），读用 `parse_hex`。测试里用 `color::set_color_picker(cx, \|当前, 回调, w, cx\| …)` 换掉系统的（测试窗口没有平台句柄，不换也什么都不开） |

### 滚轮归谁

能滚的东西嵌在能滚的东西里（条目页里的情节规划器、「下面的条目」的列表和看板、版本历史里的预览、限高的多行输入框），滚轮照浏览器的规矩分（`dr_ui::wheel`；作者 2026-12-29：「鼠标放情节规划器上面时，滚动会失灵」）：

- 指针下面那个还能往这边滚，就滚它；滚不动（内容全看得见，或者到头了）就滚外面那个。两个不会一起动（2026-12-09）。
- 一下滚动从谁开始就归谁，直到停下：格子滚到底，同一下不会接着拖动页面；页面滚着的时候，格子从指针下面经过也不会把滚轮抢走。触控板自己会说一下从哪开始；鼠标滚轮两格之间隔半秒以上，或者指针挪开了，算新的一下。
- 横着滚不交给外面：页面只上下滚，GPUI 会把横着的也当成上下。
- 手指推的照旧：从哪里推起就一直归哪里。

嵌在里面的写 `.overflow_y_scroll().track_scroll(&h).shares_wheel(&h)`（`list()` 写在包它的那个 `div` 上，给 `ListState`），或者直接用 `components::scroll_inside`、限高的 `scroll_within`；页面里只左右滚的一行用 `scroll_x_inside`。外面那个是 `scroll_y`，或者在自己的 `on_scroll` 里叫一声 `wheel::around`（条目页）。浮层、对话框、左右栏仍用 `scroll_y`，滚轮整个归它们。规则的测试是 `dr-ui/tests/wheel.rs`，真条目页里的是 `dr-view-elements/tests/page_wheel.rs`。

### 浮层

旧客户端有四套浮层外壳（悬停卡 `HoverCardShell`、图上点开能展开成编辑器的卡 `EntityCardPopoverShell`、菜单 `AnchoredPopover`、按点位弹出的 `ContextMenuSurface`）加 `Modal`，定位函数四个，共约 2.4k 行。dr-ui 只有一个浮层层和一个定位函数：

- `overlay::float(Place, Layer, 元素)`：用 GPUI 的 `deferred` 画在整个窗口之上（相当于旧版 portal 到 `body`、`position: fixed`），`Layer` 是 `Popover` < `Dialog` < `Notice`。
- `Place` 有五种锚：`Place::Rect { rect, align, gap }`（贴着一个矩形：下方，按起点 / 居中 / 终点对齐，下面放不下就翻到上面）、`Place::Above { rect, align, gap }`（同上，但先放上面、上面放不下才翻到下面；PT3 另存对话框底部「覆盖…」的列表用）、`Place::Beside { rect, gap }`（贴在矩形旁边、顶边对齐：右边放不下而左边更宽就放左边，旧版的 `right-start`；F4d 第四轮为审阅卡的来源卡加的）、`Place::Point(点)`（左上角对着这个点，碰到窗口边就往左、往上翻）、`Place::Center`（窗口正中）。不管哪种都留在窗口里 8 px 以内。
- 落在哪里由纯函数 `overlay::place(place, 内容尺寸, 窗口尺寸)` 算，`components/overlay.rs` 的测试守着：下方、翻到上方、贴边、按点翻转、居中。
- `MenuItem::plain(id, 文字)` 是没有图标的一行（一列名字，同一个菜单里要么都有图标要么都没有），`Menu::exactly(宽)` 用设计给的宽度（PT3 的「覆盖…」列表 220）；两者都只加不改。
- 菜单、悬停卡、下拉列表、对话框都走它；以后图上点开的卡（要素全景、故事图谱）用 `Place::Point` 或 `Place::Rect`，能展开成编辑器只是卡里的内容变大，不另起外壳。悬停的停留和宽限沿用 `tokens::motion::dwell`，数值与旧版 `src/renderer/lib/motion.ts` 相同。
- `SidebarCards::dismiss(cx)` 关掉一个侧栏列表开着的那张卡：行里自己的按钮（层级行行尾的「＋」）不让按下传到行上时，由它自己关，和按在行上一样（2026-12-03，只加不改）。
- `ContextMenuSurface` 主要是手机长按菜单，新版不做右键菜单，不搬。

### 给设置注册表用的控件约定

设置面板以后由一张声明式注册表驱动（键、类型、默认值、范围、分区、文案键、搜索词），所以取值的控件都是同一个形状，能按类型批量生成：

```rust
控件::new(id, …, 当前值)          // id 直接用设置的键
    .on_change(|新值, window, cx| …)
    .disabled(bool)
```

| 设置的类型 | 控件 | 值的类型 |
| --- | --- | --- |
| 开关 | `Switch` | `bool` |
| 只看当前 / 整个项目这类两态 | `ScopeToggle` | `bool` |
| 不超过 4 个选项的单选 | `Segmented` | `usize`（选项下标） |
| 超过 4 个、或选项是实体 | `Select` | `usize` |
| 一组各自独立的开关 | 每项一个 `Chip` | `bool` |
| 文字 | `TextField`（实体，订阅 `FieldEvent::Changed`，只报告提交后的文字）；多行用 `TextArea` | `String` |
| 有范围的数值 | `Range` 加旁边的 `NumberField`，两个用同一个值、同一个回调（`step` 给滑块，`decimals` 给数字框，单位写在数字框尾） | `f64` |
| 颜色 | 色板还没做，见「下一步」 | — |

砂笔与玻璃的底层件（`dr_ui::sand`、`dr_ui::glass`）：

| 件 | 说明 |
| --- | --- |
| `text::wrapped(文字)` | 界面上的一段文字，按编辑器的中文规则换行（`prose-linebreak`：点号和后引号不落行首、英文单词不拆、放不下的标点悬挂）。字体、字号、颜色、行高跟外面；外面的 `text_center()`、`whitespace_nowrap()`、`line_clamp(n)`、`text_ellipsis()` 照样生效（或 `.max_lines(n)`），所以 `div().line_clamp(2).text_ellipsis().child(文字)` 改成 `.child(wrapped(文字))` 就行。悬停卡摘要、空状态那句话、对话框副标题已经用它 |
| `selectable::selectable(id, 文字)` | 能用鼠标选、能复制的只读文字（2026-12-17，Agent 的回复和作者的消息用）：换行同 `text::wrapped`，可带样式、链接（按下即打开，不开始选）、链接前的图标（复制时跳过）和砂笔下划线。`in_selection(&TextSelection, 组, 段序号, Joint)` 把它放进一个视图的选区：一组（一条消息）的字摊成按阅读顺序编号的段，选区两端是（段序号、字节偏移）；拖动跨段，双击选词，三击选段，Shift 延伸；`TextSelection::copy` 把选中的字按段间的 `Joint`（空行、换行、制表符）接成纯文字放上剪贴板。选中的底色同输入框（强调色淡底，失焦更淡）。宿主把 `TextSelection` 的焦点挂进自己的树并接 ⌘C，见 [M31](../modules/m31-agent-panel.md)「回复的字能选、能复制；位置链接」 |
| `sand::icon(Icon, 尺寸, 颜色)` | 132 个砂笔图标，`Icon` 是编译期枚举（从 `assets/icons/` 生成，测试守着两边一致） |
| `sand::thinking(…)` | 思考的星芒，六帧来回播，每帧 120 ms；停下时是整颗钝头星 |
| `KindMark` | 实体记号：章节圆印（按 id 取六枚之一）、要素方印、故事线短横、类目折角、构想小漩涡（不在分组里更淡）、构想分组、素材纸条、通览全书的强调色星号；空心版给 Preview。出现时从 0.8 倍淡入长大（0.3 s），`.shown(false)` 整块淡出 |
| `SandFrame` | 选中 cell 时画出的砂笔框：从记号旁起笔，60 ms 后沿路径 0.38 s 画完；挂上时已选中的直接显示画好的样子；取消选中整框 0.3 s 淡出。宽度变化时用同一个种子按新尺寸重算，左边不动。`.rest(强度)`：没选中时留一道淡框，在几档强度之间淡入淡出（M19 的区域批注：平时 0.5、指着 0.8、已解决 0.28）；`.seed(种子)`：固定一笔，每次选中沿同一笔重画；`.oval()`（2026-12-13）：按词条盒子比例画扁椭圆干笔环（`stroke::draw_oval`），供 `Choices` 状态选择使用，复用同一套 0.38 s 描绘与 0.3 s 淡出。画不画都不占格子里的位置（r1206）：放在有间距的一排里，前面那格间距由格子自己补成留白，选中前后里面的东西不挪；`SandCell::clear_left(宽)` 让格子连同框从前面的东西（折叠箭头）右边再往里这么多起，里面的东西不动 |
| `Readout` | 砂笔读数：一笔干笔，长度就是值；短值从笔的起头截取，最后 12 px 变干变细，后面铺一层散砂表示还没写到的部分；淡入 0.24 s，值改变 0.25 s 滑到新长度 |
| `glass::glass_box(id, Kind, Mode, selected, Spec, …)` | 自己做玻璃控件时用：一个带玻璃层、接好悬停和按下的 `div` |
| `glass::surface(Ground, 元素)` | 声明一块平色底，里面的玻璃和砂笔据此遮盖、叠色 |
| `Spec::filled(颜色)` | 自带不透明底的控件（输入框、浮起的按钮、开着的 chip、开关轨道）：中间按自己的底遮盖，圆角外按四周的底补回 |
| 不要给玻璃控件加 `opacity` | GPUI 的透明度乘到每个图元上，盖子一变淡，中间的纹理就透出来；要淡就淡内容和底色 |
| `glass::Kind` | `Hidden`（静止看不见）、`Rest`（静止细线）、`Surface`（卡片和长药丸：按下不加深、照样流动）、`Still`（只读：悬停不变） |
| `glass::Mode` | `primary`（常驻选中）、`waiting`（平时流动、悬停停）、`loading`（深一档、2.4 s 一圈地快流）、`disabled` |

过渡（`dr_ui::transitions`）：

| 件 | 说明 |
| --- | --- |
| `PageTurn` | 稿纸翻页：新页盖在旧页上 180 ms 原地淡入，旧页一直完整地留在下面，盖满才撤；中途再换页，正在淡入的那页停在下面完整显示，下一页从它已有的浓度接着淡入 |
| `Push` | 重冰推进：整块内容被推开、另一块进来，265 ms 先慢后快；新来的一块四边晕出发丝玻璃，落地后 340 ms 淡出；方向按序号左右 |
| 水波 | `Segmented` 换选时用。`PillGroup` 2026-12-27 起不用 |

## 令牌

都是编译期常量，没有按名字查的表（`dr_ui::tokens`）。

- **颜色**（`Palette::LIGHT` / `Palette::DARK`）：桌面、稿纸、侧栏轨道、墨 1–6、发丝线、强调色、危险色、批注色、六种故事线色、无色玻璃、内晕提亮、投影墨和浓度、砂笔浓度与提亮。数值从 `src/styles/index.css`、`materials.css`、`desktop-typography.css` 原样搬来，HSL 在编译期换算成 sRGB，测试拿浏览器的换算结果对过。
- **字号**（`TypeScale`）：四档界面字号（较小 / 标准 / 较大 / 最大；0.1 的「最小」和「较小」一样大，2026-12-29 去掉），默认标准；正文、次要、说明、强调、标题、行高、控件高、列表行高、菜单行都按旧版的「基数 + 档位增量」算。`label` 是侧栏 Panel Tab 的字号：小 / 标准 / 大分别 11.5 / 13 / 15 px（workspace.md）。
- **章节页**（`tokens::page`）：稿纸上正文周围的东西，跟着纸、不跟界面字号：页眉 9.5 px、标题 42 px 行高 1.3、梗概比正文小 2 px 行高 1.5、⁂ 20 px 和它的 48 × 32 指针区、动作行 22 px、停 70 ms 才展开、展开 150 ms 收回 110 ms、悬停打开后 250 ms 内的点击不算、空章提示离第一行 96 px、幕扉页上 120 下 112 幕名 30 px 一笔 180 px。数都来自旧版的 `.page__*`、`chapter-end-menu.css`、`guide.css`、`all-chapters.css`。
- **间距与圆角**：圆角只有 1 / 2 / 3 px，16 px 只给菜单、悬停卡和写字的片，菜单行 4 px；圆形玻璃 28 px、图标 16 px、托盘留白 4 px；菜单宽 240 / 320 / 420、悬停卡 248。
- **动效**（`tokens::motion`）：结构性开合 420 ms、重冰推进 265 ms、翻页 180 ms、一颗药丸展开 340 ms、桌面顶上那一行整排长开和收回都是 240 ms（`motion::dock::GROW`；原来 340 和 300，作者 2026-12-27：「略微提高一下桌面端药丸和记号状态随滚动切换的速度，现在切换得有点慢」，指上去时也是这一份）、浮入 160 ms、推波 1.125 s、弹簧（刚度 150，归一到 520 ms）、玻璃（晕开 0.24 s、退回 0.28 s、按下 40 ms、15 s 流一块纹理、加载时 2.4 s）、水波（`wave::duration` / `SETTLE`，只有 `Segmented` 用；2026-12-27 以前 `PillGroup` 有自己的一档慢的）、砂笔（画 0.38 s、每多一行 0.12 s、淡入淡出 0.3 s、浓度变化 0.24 s）、停留与宽限（悬停卡 220 / 220 ms、滚动静止 180 ms、加载 240 ms、指针离开后标签坞收回小点 260 ms 即 `dwell::DOCK_COLLAPSE`）。曲线是 `cubic-bezier` 的四个数，运行时用牛顿法求解；令牌页把五条曲线画出来对照。`RailSpace` 另增 `head_height`（标准 40 / 较密 34）统一右栏各面板顶栏高度。
- **减少动效**：`ThemeSettings::reduce_motion`（不设就跟 GPUI 的系统值），打开后所有过程直接到位。设置里的「关闭动态效果」经 `theme::set_reduce_motion` 写它（开是 `Some(true)`，关是 `None`，见 [F6 的 M08 小节](f6-shell.md#m08-设置第一批)）。例外是表示「还在进行」的记号，关了也照常动（作者 2026-11-16）：加载圈 `spinner`、没有总数的 `Progress`、`sand::thinking`（调用方只传在不在跑）、批注风车 `PinwheelTrack::sample`（不再收减少动效的参数）；外壳的同步云一明一暗也照常，只有出现和消失的淡入淡出直接到位。

## 字体

用到的字体都是 SIL OFL 1.1，可以再分发：

| 角色 | 旧客户端（CSS 字体栈） | 新版的 | 西文 + 中文 | 字重 | 每个文件 |
| --- | --- | --- | --- | --- | --- |
| 界面、实体 | Source Sans 3 + Noto Sans SC | **Drifting Sans** | Inter + Noto Sans SC | 400 / 500 / 600 | 约 10 MB |
| 结构、正文默认 | Newsreader + Noto Serif SC | **Drifting Serif** | Newsreader + Noto Serif SC | 400 / 700，各有一个斜体 | 约 14 MB，斜体约 15 MB |
| 索引 | Sarasa Mono SC | Sarasa Mono SC（原样） | — | 400 | 13.4 MB |

**2026-12-06 作者定：界面字的西文换掉 Source Sans 3。** 作者在群岛详情卡上看到几行意外落到系统字体（SF Pro）的小字，觉得比旁边的 Drifting Sans 好看，要推广；又说「SF Pro不能用。找个Windows也有的字体替换掉。」SF Pro 不能随 App 分发，所以监管会话定 Drifting Sans 的西文换成 **Inter**：OFL 1.1、观感最接近 SF、打进 App 里 Mac 和 Windows 一模一样。取 14 pt 的光学尺寸（Inter 的正文那一端，界面字多在 12–15 px，SF 在这个字号也是 Text 那一档）。中文仍是 Noto Sans SC；Drifting Serif 和等宽字都没动。同样的字号下 Inter 比 Source Sans 3 宽：英文词约宽 12–15%，数字约宽 19%，小写字母也高一些（x 高 0.546 em，Source Sans 3 是 0.478）。

为什么要「合成」字体，而不是照 CSS 那样一个字体栈：

- **GPUI 在 macOS 上不能回退到它从内存里载入的字体。** 它的回退列表交给 CoreText，而 CoreText 只认系统里注册过的字体，所以「Inter，缺字找 Noto Sans SC」这条路在自带字体之间走不通，缺的中文会掉到系统字体上——正是 Zed 已知的那个问题（斜体乱码、非 400 字重回退失败）。
- **GPUI 只在几个静态字面之间挑字重**，可变字体永远画默认那一档。
- 所以每个字族是几个静态字面，每个字面里同时有拉丁和中文字形：拉丁取 Inter / Newsreader，其余全部取 Noto，界面上任何一个字都不靠回退。

**没指定字体的字也是 Drifting Sans。** GPUI 给没说字族的字用它的默认值 `.SystemUIFont`，就是系统的界面字体（macOS 上 SF Pro，Windows 上 Segoe UI）；以前窗口的根上没设字体，于是群岛详情卡的说明、「Relations」「Often together」那几行、图例、关系线上的名字这些没写字体角色的字，都画成了 SF Pro（2026-12-06 查清）。现在 GPUI 单独画的每个根都设界面字体（`DrStyled::ui_root()`）：窗口的根（工作区、书架、库打不开的那一页，「关于」窗口本来就设了），以及拖动时手里的那张预览（它不在窗口的树里，自己是一个根）。浮层（`deferred`、`anchored`）排版时还在树里，跟着根走，不用另设。提示（`Tooltip`）自己设了字体。测试 `dr-shell/tests/fonts.rs` 换了一个会记账的文字系统，打开工作区的左栏（不铺满、铺满各一次）、账号菜单和设置，断言没有一个字是用系统字体排的，没写字体的一段字、一张浮动卡和悬停卡底部的一行操作都是 Drifting Sans（去掉根上的字体或把操作行改回等宽字，它都会失败）。

**悬停卡底部的操作行用界面字**（2026-12-06）：旧客户端的 `.hover-card__row` 用等宽字，新版照搬了；作者截图里看板卡片的悬停卡（Write comment / Open / New / Edit template …）因此是等宽字，和其他菜单不一样。现在 `CardAction` 和下拉菜单的行一样用 Drifting Sans，字号行高不变。

**Drifting Serif 有斜体，另外两个字族没有**（2026-12-27；作者：「好像Italic现在渲染没有实际效果，并没有斜体」）。GPUI 在 macOS、iPhone 和安卓上只从字族自己的字面里挑，从不自己压斜，所以以前正文里的斜体画出来是正的。中文本来就没有斜体，`build-fonts.py` 把常规和粗体两个字面整个绕基线压斜 12°（`provenance.json` 里的 `slant_of`、`slant`），拉丁和中文一起斜，和浏览器画的一样；字宽、行框和字形替换都是正体的，设成斜体不挪一个字。测试 `the_serifs_italics_lean_and_are_as_wide`。正文设成无衬线、等宽或系统里别的字体时，那个字族自己有斜体才斜。

**界面自己不用斜体**（2026-12-27）。标签页预览的名字原来要的是斜体，画出来却一直是正的（那时没有斜体字面；Windows 上 2026-11-24 起也不斜）；有了斜体字面以后，它们会忽然都斜起来。所以预览的名字改成浅一档的墨（墨 3）加空心的记号，和手机上一样，时间线泳道名、头像里的字、设置「关于」最下面那句都是正体；`DrStyled::italic_face()` 和 `SandCell::italic` 去掉了。

### 字体是构建产物，不进 git

102 MB 的字体一旦进了公开仓库的历史就删不掉，所以仓库里只有「配方」：

- **钉住的来源**（`next/crates/dr-ui/assets/fonts/provenance.json`，入库）：每个上游文件的地址、SHA-256 和版本。
  - Inter 4.001、Newsreader 1.003、Noto Sans SC 2.004、Noto Serif SC 2.003：google/fonts 仓库某一个提交（`86aced91`）里的完整可变字体（Inter 是 `ofl/inter/Inter[opsz,wght].ttf`）。Noto Serif SC 和旧客户端是同一个版本。2026-12-06 以前界面字的西文是同一个提交里的 Source Sans 3 3.052。
  - Sarasa Mono SC 1.0.43：上游发布页的 `SarasaMonoSC-TTF-Unhinted-1.0.43.7z`，取其中的 Regular，原样使用。它的哈希和旧客户端记下的一致。
  - 还记了每个生成出来的字体文件的 SHA-256。
- **生成脚本**（`next/crates/dr-ui/script/build-fonts.py`，fontTools 4.60.1）做五件事：
  1. 下载并核对哈希，下载过的留在缓存里重用；
  2. 把可变字体在目标字重上切成静态字面（Newsreader 取 16 pt 的光学尺寸，从 2000 缩到 1000 单位；Inter 取 14 pt，从 2048 缩到 1000 单位）；
  3. 拉丁和中文合并成一个文件，把中文的基线表（BASE）放回去；fontTools 合并时会加一条「两边都有的字形改用中文那份」的替换（`locl`），脚本只把它留在中文、日文两种文字下面，英文段落里仍画 Inter / Newsreader 自己的字形（`latin_stays_latin`）。2026-12-06 以前没去掉它：所有英文都画成 Noto 的拉丁字母，撇号 ’ 占一个全角（「Darcy’ s」）。测试 `latin_runs_keep_the_latin_glyphs` 守着它；Drifting Sans 的行盒（`provenance.json` 里的 `line_box`）固定成换字体以前的那个，见下面「行高和基线」；
  4. 改名，并把时间戳固定，所以同样的输入总得到同样的字节；
  5. 和 `provenance.json` 里记的结果对一遍，对不上就报错。改了某个来源时加 `--update` 重新记录。
- **输出**在 `next/.cache/fonts`，`next/.gitignore` 忽略它。7z 用系统的 `tar`（bsdtar 能读 7z）打开，没有就用 `7z`。本机从零下载、生成过两次，字节完全一致。
- **哈希只在 CI 那样的环境里记**：Python 3.12 加 `pip install fonttools==4.60.1`，别的什么都不装。装了 uharfbuzz 的环境里 fontTools 会换一种办法打包 GPOS 表（溢出时用 HarfBuzz 的重排，而不是把每个查找表都升成扩展表），字体一样、字节不一样，CI 就对不上。2026-12-06 这样查出来过：字体修复那次的哈希是在别的环境里记的；同一个脚本在干净的 3.12 环境里生成 11-07 的旧配置，得到的正是 CI 当时记下的哈希。

### 行高和基线

GPUI 排一行字时，把字体的「上伸 + 下伸」那个框放在行高的正中（`padding_top = (行高 − 上伸 − 下伸) / 2`），所以字体自己的上伸、下伸决定字在行里的上下位置。macOS（Core Text）读 `hhea`，Windows（DirectWrite）在设了 USE_TYPO_METRICS 时读 `OS/2` 的 typo 值。fontTools 合并两个字体时取较大的上伸、较深的下伸。

- 换字体以前：Source Sans 3 + Noto Sans SC 合出来是 `hhea` 1160 / −400 / 0，typo 1024 / −400 / 0。
- Inter + Noto Sans SC 照样合是 `hhea` 1160 / −288，typo 969 / −241。行高不变（行高都是界面自己定的像素数），但基线会往下挪：macOS 上约 0.056 em，Windows 上约 0.052 em（13 px 的字约低 0.7 px）。
- 所以 2026-12-06 把 Drifting Sans 的 `hhea` 和 typo 值固定成换字体以前的数（`provenance.json` 的 `line_box`，`build-fonts.py` 的 `keep_line_box`），中英混排时每一行的行高、基线都和以前一样；Windows 裁剪用的 usWin 值仍取合并的结果（1160 / 322），盖得住两边的字形。测试 `fonts::tests::the_sans_line_box_stayed_put` 守着。
- 2026-12-13 给 Drifting Serif（`DriftingSerif-Regular.ttf` / `Bold.ttf`）补上同样的 `line_box`（`hhea` 1151 / −400 / 0、typo 880 / −265 / 0，`fontTools 4.60.1` 重建并记录哈希）：未设前合并结果的 `hhea` 中点高达 432.5，使 `Role::Structure` 与 `Role::Prose` 整体偏低约 0.05–0.10 em；对齐后中点 375.5 与 Drifting Sans（380）平齐，测试 `fonts::tests::the_serif_line_box_is_balanced` 守着。
- 带来的好处：Inter 的大写字母高 0.727 em（Source Sans 3 是 0.660），在这个行盒里大写字母的中心正好落在行的正中附近（偏下约 0.016 em，以前偏下 0.05 em）；中文的位置和以前一样。

### 程序怎么找到字体

`dr_ui::init` 在启动时按顺序找第一个六个字面都在的文件夹：

1. 环境变量 `DRIFTING_FONTS_DIR`；
2. macOS 应用包里的 `Contents/Resources/fonts`；
3. 可执行文件旁边的 `fonts`（以后装好的 Windows 应用）；
4. 在工作区里构建的东西（应用、样张、测试都在 `next/target/` 下）：工作区的 `.cache/fonts`。

找到后把文件映射进内存交给 GPUI：按需读页，启动时不用读 102 MB。一个都找不到时不退回系统字体，而是返回错误。错误的文字写明跑哪条命令、找过哪几个位置。

打包时由打包脚本调用 `crates/dr-ui/script/install-fonts <Resources 目录>`，把字体和许可证拷进包里；`bundle-mac` 已经这样做了。

### 许可

合成出来的是 OFL 所说的「修改版」，所以换了名字（不用 Source 这个保留字体名：Noto Sans SC 的许可声明里保留了它），保留全部上游版权声明，仍按 OFL 1.1 发布（`assets/fonts/OFL-1.1.txt`，和字体一起拷进包里），不并入客户端的 AGPL。旧客户端界面用到的字体都有再分发权，没有因为许可放不进来的。

Inter 的 OFL 没有保留字体名（google/fonts `86aced91` 的 `ofl/inter/OFL.txt` 只有一行版权声明），它的名字表里有一句商标声明（「Inter UI and Inter is a trademark of rsms.」）。合成的字体本来就改叫 Drifting Sans，不用 Inter 这个名字；版权声明（字体名字表第 0 项）和商标声明（第 7 项）原样留着。`OFL-1.1.txt` 开头 2026-12-06 改成实际用到的五个上游字体各自的版权声明；以前那一行是 Inter Tight 的，抄错了。

旧客户端正文默认用系统宋体（`ui-serif`、Songti SC），系统字体不能打包；新版正文默认用 Drifting Serif。作者以后在设置里选系统字体时，按名字显式指定那一款，同样不靠回退。

## 素玻璃怎么画

- **控件玻璃**（`glass/paint.rs` 的 `paint_cover`）：照 P0-D 的乙。纹理（`glass-thick.png`，150 px 一块）包成单色 SVG，GPU 按当前颜色和强度铺满控件；再用底色盖住中间：一块内缩 1 px 的实色留下那条 1 px 的边，一块柔边阴影做内晕的渐隐；圆角外面用四周的底色补回去。流动就是挪纹理的位置。
- **底下不平的地方**（图片、字海、压在正文上的东西）传 `Ground::Uneven`，自动退回丙：均匀 1 px 边加一层内阴影，浓度按纹理平均透明度折算。
- **菜单和悬停卡的边**照旧版的做法：预先着好色的 `glass-ring.png` 铺在一层内缩 1 px 的不透明桌面色下面，露出来的就是一圈细线。纹理按 150 px 一块平铺，GPUI 会把一块图的圆角压到这块宽高的一半以内，所以平铺的网格挪到离原点最近、又不落在四边各 32 px 带子里的位置，每个 16 px 的圆角都整个落在一块里。上一轮没这样做，网格线碰巧落在角附近时，悬停卡右下角圆角外会露出一小块方角（上一轮的浮层截图里有）。
- **浮起的玻璃**（工具条、浮着的侧栏开关、通知药丸）垫不透明的稿纸色。2026-12-03 起作者把外壳里站在桌面上的两组改成透明素玻璃（静止细线、不垫底）：稿纸右下角的工具托盘、竹子、一炷香，和左栏收着时红绿灯右边那一排按钮（见 f6-shell.md）；2026-12-04 作者定：分栏中缝上那颗竖着的药丸（交换、取消分栏）也是透明素玻璃，⌘F 查找条仍垫不透明稿纸色；外壳里不再有用 `IconButton::floating()` 的地方。2026-12-29 起，稿纸右下角那几颗在稿纸伸到底下的地方垫 85% 的稿纸色（和顶栏药丸一样），在桌面上照旧不垫。
- **状态**（`glass/state.rs`）：静止细线（强度 0.85、无内晕）→ 悬停 0.24 s 晕开、15 s 流一块纹理 → 按下 40 ms 内强度 ×1.7、内晕 ×1.3 并停止流动 → 松开 0.28 s 退回当时该在的状态；选中和悬停一样亮但静止，悬停也不让它流动；离开时流动停在原处不复位；按下覆盖选中。没有投影、顶边高光或上下不对称的边。
- **取样位置**：小块玻璃固定取纹理上最稠密的那块（-96, -132），大块玻璃在四个位置里轮换，和旧版一样。
- **深色**：内晕往白里提 45%。遮盖法里边和内晕只能用同一种颜色，取两者中间（P0-D 已说明，作者已看过）。

## 输入框与组字

- 走 GPUI 的 `EntityInputHandler`。组字规则是 F4 拆出来的共用 crate `gpui-ime` 的 `LineComposer`（它原本就是从这里的 `Composer` 搬过去的，编辑器用同一个 crate 里的 `Overlay`），dr-ui 自己那份删了。dr-ui 只补两样：字素簇边界（`input::Graphemes`，`unicode-segmentation`），和让系统输入法丢弃拼音的那一下（`input/ime.rs`）。
- **组字期间的内容不提交**：拼音显示在框里（带下划线），但 `text()` 不含它，`FieldEvent::Changed` 只在提交后的文字变了时才发；组字中按回车是输入法的，不会触发提交。
- **失焦清掉，并让系统丢弃**（作者定的，和编辑器一致，`gpui_ime::BLUR_RULE`）：焦点离开、切到别的应用或窗口时，正在组的拼音直接丢掉，什么都不提交；同时告诉系统输入法也丢掉——macOS 是这个窗口自己的视图的 `[[view inputContext] discardMarkedText]`（不用 `currentInputContext`，切窗口时那已经是别的窗口的），Windows 是这个窗口还有键盘时的 `ImmNotifyIME(…, NI_COMPOSITIONSTR, CPS_CANCEL, 0)`。GPUI 没有这个接口，所以 dr-ui 直接调（`objc2`、`windows`，都是 GPUI 自己已经在编的版本）。测试或别的宿主可以用 `input::set_discard_marked_text(cx, |window| …)` 换掉这一下。
- **组字中点一下，也丢掉拼音**（macOS，2026-12-25）：GPUI `0.3.0` 起，输入法没理这一下点击时，GPUI 会在框的鼠标按下之前叫它丢掉组字、再调 `unmark_text`。平时 `unmark_text` 是「上屏」，点击途中来的（`ime::pointer_press_in_flight`，和编辑器认法一样）改成丢掉，光标落在点的地方。测试 `a_press_drops_the_composition_and_places_the_caret`（`tests/field.rs`、`tests/area.rs`）；真输入法没验过。
- **失焦之后输入法送来的字不收**：失焦到下一帧之间，窗口还会把输入法的调用转给这个框；这时框已经没有键盘，送来的字（比如输入法迟到的上屏）一律不收。
- 一行就是一行：粘贴和输入法送来的换行都变成空格。按字素簇移动和删除。
- **提示字放不下就收成「…」**（2026-12-25）：以前按框的宽度硬切，德语、法语的设置搜索框会断在字中间。测试 `a_placeholder_wider_than_its_field_ends_in_an_ellipsis`。
- **Tab 在一张表单的各格之间走**（2026-12-25）：表单的外层用 `input::tab_through(form, stops)`，⇧Tab 往回，走到头接回第一格；输入法送来的制表符不进框。测试 `tab_walks_the_fields_of_a_form`（`tests/field.rs`）。
- **Tab 走遍一处的控件**（`dr_ui::walk`，2026-12-29）：Tab 在 App 里大多归正文（缩进、列表选中），所以控件自己不是停靠点；整块都是控件的地方（设置页、「全部项目」那一行）用 `walk(外层, 焦点)` 包起来，里面的 `Button`、`IconButton`、`Switch`、`Select`、`Range`、`Segmented`、`ColorSwatch`、`MenuItem` 和输入框就自动是停靠点，Tab 只在里面转；自己画的行用 `walk::stop`。键盘在哪里由 `walk::ring` 画：和悬停一样的流动玻璃；本来就有静止细环的（选中的、主按钮）画成按下时那样深，和细环分得开。只在上一下是按键时画（和 `Range` 的光晕一样）；滚动区后面放 `keeps_caret` 就会跟着滚。`Segmented` 整排一站，← → Home End 换。在里面打开的 `Dialog` 自己拿键盘、自己转、Esc 关；画在别处、盖在它上面的用 `walk::over` 包一层；对话框自己有回车键的，把焦点交给 `Dialog::keyboard`。测试 `tests/walk.rs`。
- 光标 530 ms 闪一次，只在有焦点时；失焦后计时器停掉。

无边框的两种（第四个里程碑）：

- **`TextField::bare()`**：同一个单行输入，只是不画框。它不设字体、字号、行高和颜色，全从外面那层 `div` 继承（GPUI 的文字样式是一路往下传的，实体视图也在里面），高度就是外面的一行高；停用时字变成墨 4。作品主页的书名平时就显示在这个框里，不用「点了才换成输入框」。
- **`TextArea`**：多行，同样无边框、样式全跟外面。
  - 组字规则和单行的完全一样（同一个 `LineComposer`，组字中不报告、按键归输入法、失焦和切应用都丢弃并让系统丢弃、失焦后迟到的上屏不收）。`LineComposer::insert` 会把换行压成空格（它是一行的），所以多行输入自己拼换行。
  - **排版**：每段先不折行排一次（GPUI 的 `shape_line`），用 `prose-linebreak` 的 `break_rows` 按宽度定断点（`Overflow::Hang`，和编辑器一样），再把排好的整行按断点切开、一行一行画（`ShapedLine::cursor().take_until`）。高度在排版阶段就按宽度量出来（`request_measured_layout`），所以外面的布局知道它要几行。GPUI 自己的折行不避行首标点：最初用它的时候，样张里简介的「。」被单独折到了下一行行首；换成这套规则后它悬挂在行尾。
  - **键**：←→ 按字素簇；↑↓ 换行时记住起始的横向位置（一串上下键里一直对准它），第一行再按 ↑ 到开头、最后一行再按 ↓ 到结尾；Home / End（以及 ⌘← / ⌘→）到这一行的头尾，⌘↑ / ⌘↓（Windows 是 Ctrl+Home / Ctrl+End）到全文头尾；⇧ 加方向键选择；⌘A 全选；回车换段，`.submit_on_enter()` 的标题回车就提交；⌘↵ / Ctrl+Enter 提交，Esc 取消。按键都在自己的键上下文 `DrTextArea` 里。
  - **软换行处的光标**：一个位置既是上一行的末尾、又是下一行的开头。按 End、点在一行末尾之后、上下移到一行末尾时，光标留在上一行的末尾；其余时候在下一行开头。
  - 指针：单击放光标，双击选一个词（按 Unicode 词边界，汉字一个字一个词），三击选一整段；按住拖动选择；⇧ 单击扩展选区。
  - 输入法的候选窗贴着组字所在的那一行（`bounds_for_range` 按排好的行算）。

`tests/field.rs` 和 `tests/area.rs` 用 GPUI 的测试平台验证（它的占位字体每个字一样宽，0.6 em，所以断在哪里是确定的）。单行：组字中不报告、回车不提交；失焦丢掉拼音、不报告改动、只让系统丢弃一次（没在组字时失焦一次都不调）、失焦后迟到的上屏不收；切换应用同样丢掉；无边框的高度就是外面那一行（34 px 字、44 px 行高时是 44），带框的还是控件高度。多行：按宽度换行、一行一行长高、新段另起一行；↑↓ 对准起始的那一列，最后一行短时停在行尾、回来还找得到那一列，第一行再往上到开头、最后一行再往下到结尾，⇧↓ 向下选一行；软换行处 End 留在上一行，在下一行开头打的字落在下一行开头；回车换段、⌘↵ 提交、Esc 取消；标题回车提交、换行变空格、组字中回车不提交；失焦丢掉拼音、只让系统丢弃一次、迟到的上屏不收。

Windows 那段调用在这台 Mac 上编不了 dr-ui（GPUI 的构建脚本要 Windows 的资源编译器），单独抽出来对 `x86_64-pc-windows-msvc` 做过类型检查和 clippy，真正编译在 CI 的 Windows 上。真实输入法（系统拼音、搜狗、微信等）要按 [benchmarks.md](../benchmarks.md) 的输入法矩阵人工测，见「待协调」。

## 读屏与缓存视图（GPUI 的 G7）

F4c 发现 GPUI v1.27 的 G7：读屏软件连着时，一个缓存视图（`AnyView::cached`）在别处重画、自己被原样重放的那些帧里，不重新建它的无障碍节点，里面的东西就从读屏树里掉出去（光标一闪就掉）。`gpui-prose` 的绕法是读屏连着时编辑器不走缓存（`input::a11y::editor_view`）。

dr-ui 查过，**碰不到**：

- dr-ui 里没有一处 `.cached(…)`。组件都是 `RenderOnce`，每帧随所在的视图一起重建；`TextField`、`TextArea` 是实体视图，但作为子视图放进去时 GPUI 每帧都调它的 `render`，不缓存。所以按钮、滑块、药丸组、标签坞这些设了读屏角色和名字的，每帧都在树里。
- 整个 `next/` 里用缓存视图的只有编辑器（已绕开）、`gpui-prose` 的探针和 spike，以及 r1206 P 起外壳里「被盖住的层」（见下一节，读屏连着时同样不缓存）。`dr-view-*` 没有。
- 以后谁要把一块放了 dr-ui 组件的界面做成缓存视图（比如为了性能缓存侧栏），照编辑器的做法：读屏连着时（`window.is_a11y_active()`）不调 `.cached(…)`，直接把实体当子视图放进去。GPUI 打了 F4 台账里的 `0003-a11y-draw-views-uncached.patch` 以后就不用管了。

另外一件相关的事：dr-ui 的两种输入框现在**还没有进读屏树**（没有角色，也没有把文字报给读屏），读屏软件看不到它们。要做就得像编辑器那样把文字切成 AccessKit 的文字段，见「下一步」。

## 盖住的层不重画（r1206 P）

作者说设置页、铺满的左栏滑起来卡（2026-12-06）。量出来一半的时间花在**看不见的东西**上：GPUI 每画一帧，窗口的根视图（`Workspace`）都重新渲染，它下面没缓存的子视图跟着全部重来，设置页盖住整个窗口、左栏铺满盖住稿纸的时候，稿纸、Project Home、底栏的时间线、左右两栏照样每帧排版、绘制一遍。

`dr-shell/src/workspace/frozen.rs` 的 `Layer` 把外壳自己画的一部分交给一个专门的视图：

- **桌面**（背景、稿纸那一行、左右两栏、坞）在设置页打开时缓存；**稿纸那一行**在左栏或右栏铺满（满宽、动画走完）时缓存。缓存时 GPUI 原样重放上一帧（像素、点按区域、元素状态），不排版、不绘制，也不渲染里面的视图。
- 盖着的时候底下有变化，屏幕上本来看不到；盖子拿开的那一帧这一层还按缓存重放，下一帧整个窗口重画（`Window::refresh`），底下的变化晚一帧（约 8 ms）出来。里面的视图自己 `notify` 时照样重画。
- 为什么拿开时要晚一帧：层里面还套着别的缓存视图（章节的编辑器；设置页底下铺满时的稿纸那一行）。外层重放的那些帧里，里面这些视图记着的「上一帧我画在哪几段」没有跟着挪；外层一改成不缓存，里面的就会去上一帧的列表里按旧位置重放，轻则画错，重则在 `LineLayoutCache::reuse_layouts` 越界崩溃（`dr-view-page` 的测试 `a_sideways_swipe_over_what_keeps_its_wheel_leaves_the_page_where_it_is` 撞到过）。整窗重画时 GPUI 不让任何缓存视图重放，里面的都按这一帧重新记。
- 层的视图是它里面所有元素的「当前视图」，里面要下一帧的（`request_animation_frame`、`anim::keep_going_within`）通知的是它；`Layer` 把这些通知转给外壳，和没有这一层时一样（Agent 正文靠观察外壳得知自己显不显示，`dr-view-agent` 的测试 `cached_agent_bodies_follow_their_pane_and_settings_cover` 守着）。
- 读屏连着时不缓存（上一节 G7）。
- 外壳每帧仍然把这一层的元素建出来交过去（建元素便宜，贵的是排版、绘制和里面各视图的渲染），这样外壳 `render` 里各步的先后一点没变。
- 底栏铺满（`FillPlace::Bottom`）不算：底栏就在稿纸那一行里。

## 界面文字的折行缓存（r1206 P）

`text::Wrapped`（界面里会折行的字：看板卡片的标题和缩略、各处的说明）每帧都要把每段字折一次行。GPUI 的字形排版有跨帧缓存，折行（`prose_linebreak::break_rows`，标点悬挂、行首行尾禁则）没有，铺满左栏的「全部」看板滑动时它占了一帧的两成。现在按「这段字、各段字体、字号、折行宽度、这一行排出来的宽度、溢出方式」记住每段的行（`text.rs` 的 `rows_for`），只留最近两代、每代最多 2048 段，这一帧和上一帧用到的都在。测试 `rows_are_broken_once_for_what_decides_them` 守着：同样的字和宽度第二次不再折，换宽度、换字就重折，翻过一代还在。

`Wrapped` 预绘时也只切、只画内容遮罩（`window.content_mask()`）里看得见的行：整块在遮罩外就什么都不切；遮罩上方的行只算高度和行数（行数照样算进 `line_clamp`），光标直接跳过去；到遮罩下沿就停。看板卡片的缩略常常是一大段字只露出头几行，原来每帧把整段每一行都从排好的长行里切出来（`ShapedLineCursor::take_until`，每切一行复制一遍字形）再交给绘制裁掉。

## 一帧里少做的几件小事（r1206 P2）

铺满左栏的看板和岛屿一帧里有几百张卡，每张卡上的几件小事乘起来就是毫秒。下面几处都只是不再重复做，画出来、点起来和原来一样：

- **`Wrapped` 不再排两遍**：排版时量高度已经把每段字排好、折好行，预绘时如果折行宽度、字号、字体和颜色都和量的那一次一样，就拿那一次的结果（`text.rs` 的 `Shaped`）；不一样（例如 Taffy 最后一次量的不是最终宽度）照旧重排。
- **`KindMark` 是一块画布**：原来是一个记号大小的盒子里套一块同样大的画布，现在画布自己就是那个盒子，大小、`flex_none` 都一样。测试 `tests/kind_mark.rs` 把新旧两种放进一行字前面、卡片正中、一段字上面、放不下的窄行里，五种缩放下比四周每样东西的位置和大小，一像素不差。
- **记号和悬停卡的状态只在要变时才写**：`KindMark` 每帧把淡入淡出瞄向它该有的浓度，瞄的就是现在的目标时 `Tween::retarget` 本来什么都不做，现在先读一下，一样就不写；`HoverCard` 每帧两次写自己的状态（键盘有没有拿着它、要不要按住不收），只在键盘拿着它、刚放开它或按住与否变了的时候写。

## 测量

M3 Pro，release 构建，1280×800 的样张、2 倍屏。帧时间是离屏（Metal 画进纹理）测的「重新渲染 + 排版 + 绘制」一整帧的 CPU 时间，原始数据在 [f5/bench.json](f5/bench.json)，用上面的 `--bench` 重跑。第四个里程碑重测（多了输入页），**这一次机器很忙**：别的会话在编译，一分钟负载约 24（之后升到 60 以上，没法再测），所以绝对数都偏高，控件页连着重画的中位数从 0.94 ms 变成 1.4 ms，而控件页这一轮一行没改。能看的是同一次里各页的相对大小和「静止时要几帧」：新的输入页整页重画中位数 0.18 ms，是六页里最轻的；六页静止时要的帧都是 0。表里记的是这一次，上一轮（负载约 4–5）的数在括号里。这次测量是在修好面板图标按钮的悬停之前跑的，那处只改了输入页角落两个小按钮的图标怎么上色。

第三个里程碑那一轮说过：按每秒 60 帧的节拍取样的几项（悬停、按下、松开、加载圈）对机器状态很敏感（帧与帧之间隔 16 ms 时降频），一行没改的「加载圈在转」也会差一倍。

| 项 | 结果 | 对照 [benchmarks.md](../benchmarks.md) |
| --- | --- | --- |
| 静止时要的帧 | 六页都是 **0**：没有在动的东西就不出帧；悬停、按下结束以后也回到 0。输入框有焦点时光标每 530 ms 闪一次，就是每 530 ms 一帧 | 「不操作时 CPU ≈ 0」 |
| 真实窗口静止时的 CPU | 第二个里程碑量的：**0.0%**（停在控件页，`top` 每 2 秒一次、共 11 次，窗口测完关掉）；P0-A 的空窗口 0.0–1.3%。第三、四个里程碑没再开真实窗口，离屏六页静止时要的帧都是 0 | 探针档 ≤ 1% |
| 整页重画一帧 | p50 0.18–1.4 ms（六页，控件页最重；输入页最轻，0.18 ms，p95 0.31 ms），p95 ≤ 3.4 ms（0.28–0.94 ms，p95 ≤ 1.5 ms） | 发布档每帧 8.3 ms |
| 悬停流动 | 每帧 p50 1.6 ms（2.5）；纹理 15 s 才走一块（每秒 10 px），所以只按约 30 帧/秒重画，约占一个核的 5%（8%），见上面关于节拍取样的说明。快的移动（按下、晕开、水波、加载时 2.4 s 一圈的流动、标签坞长出和让位）照常每次刷新都画 | — |
| 按下（40 ms 加深） | 每帧 p50 1.5 ms（2.2） | — |
| 松开并离开 | 每帧 p50 1.5 ms（1.8），0.28 s 后停帧 | — |
| 加载圈和来回走的进度线在转 | 每帧 p50 1.5 ms（0.90），每次刷新 | — |
| 找到并注册字体 | 1.3 ms（0.9；文件映射进内存，CoreText 按需读页，不在启动时读；量的时候是 72 MB，2026-12-27 加了两个斜体以后是 102 MB） | 冷启动 ≤ 300 ms |
| 首帧 | 1.5 ms（0.9；离屏，不含开窗口） | — |
| 体积 | 字体不编进可执行文件：样张 release 15.7 MB（P0-A 的空程序 8.9 MB），字体 72 MB（现在 102 MB）在缓存或应用包的 Resources 里，映射进内存按需读；静止时常驻 68 MB | — |

行为由测试守着：`cargo test -p dr-ui` 跑 76 个测试。单元测试 51 个（第六轮加了颜色的十六进制往返 1 个），其中有浮层定位的 5 个、滑块和数字框的取整与读写 3 个、Panel Tab 的推进时长和手里药丸的弹簧 2 个、菜单圆角不跨两块纹理 1 个、拖动让位与落位和药丸长出的 6 个（`components/reorder.rs`：前缘过半格就让位、宽的越过窄的、离行远了收拢、落下后各自的位置、弹簧中途改方向不跳、长出时宽度只增不减且字最后出来）、标签坞 2 个、字素边界和失焦规则 2 个、多行输入双击选词三击选段 1 个。GPUI 测试平台上的行为测试 25 个：
- 悬停卡 200 ms 时没出、230 ms 时出了，离开后 200 ms 还在、230 ms 走了；滚动收起、指针不动不会重新弹出、真正移动后才弹；
- 单行输入组字中不报告、回车不提交；失焦丢掉拼音、只让系统丢弃一次、迟到的上屏不收；切应用丢掉；无边框的高度是外面的一行；
- 对话框：不给 `on_mist` 时点雾和点 ✕ 都关；给了就各走各的，点卡片里面两个都不调；
- 界面文字：十个字宽的栏里第十一个是「，」时它悬挂、不另起一行，第十一个是汉字时才换行；`max_lines`、外面的 `line_clamp` + `text_ellipsis`、不换行、分段的高度都对；
- 多行输入（7 个）：按宽度换行并长高、上下键对准同一列、软换行处的 End 和 Home、回车换段与提交取消、标题回车提交且不换行、失焦丢掉拼音（细节见「输入框与组字」）；带框的是三行高的稿纸片、随字长高、点内边距进框；
- 翻页叠化告诉页面它的透明度：静止时 1，翻页时底下那页 1、新页从 0 起，中途在 0 和 1 之间，翻完回到 1；
- 色标：点一下按色标的颜色打开取色器，拖过的每个颜色都回到调用方；停用时不开；
- 点当前的 Panel Tab 只有 `report_selected` 时才回调；
- 滑块按下跳到指针处、拖出两端停在端点、松手后不再跟、方向键和 End 生效、到头再按不算改变；
- 数字框打「2」不预览、打成「24」预览、越界不预览而回车收回到 28、↓ 减一、乱打后离开保持原值；
- 药丸拖到第三颗的位置上换位；
- 标签坞：平时是记号，指上去展开，离开 200 ms 还开着、260 ms 后收回，调用方要它开着就不收；自己的药丸在手里时拿到行外也不收，拿回行上在第三颗处松手换位，松在行上不收；松在行外什么都不动、坞等完 260 ms 收回。

## 和旧版不一样的地方

旧版为 WebKit 做的性能补丁一律不搬：避开暂停动画样式税的 `lib/glass-awake.ts`、隐藏常驻的标签页、输入法查询的 `TextInputLookupStop` 之类。新版照它们背后的视觉规格做（玻璃平时静止、悬停才流动），性能问题在 GPUI 上本来就不存在：静止时不出帧。

下面几条是 GPUI 的限制逼出来的，按「最克制」取了做法：

- **玻璃不能整体变淡。** GPUI 的 `opacity` 是乘到每个图元上的，遮盖法的「底色盖子」一变淡，中间的纹理就透出来。所以停用的输入框、开关不再整块变淡，而是字变浅、玻璃退回淡细线；通知药丸淡入淡出的那 0.16–0.3 s 里，边临时换成均匀细线。
- **翻页叠化时新页的字略淡于底色。** 同样因为没有整组透明：新页的底色和字各自按同一浓度画，叠化中途字会比底色稍浅一点，180 ms 内看不出来。
- **水波的软边是阶梯。** 没有渐变遮罩，软边用 5 级不同浓度的竖条拼出来。
- **悬停卡的「滚动收起」**看的是对象自己的位置有没有动：它所在的任何一层滚动了就收起。卡片自己内容滚动时只会重新定位的那条，等有长内容的悬停卡时再做。
- **多选一放不下时收成单个 tab** 还没做，见「下一步」。
- **拖着的药丸不加阴影。** 旧版拖动时手里是一份静止的药丸副本按弹簧跟手，这一份照做了（刚度、不回弹都一样）；它浮在什么上面都有可能，所以玻璃边退回均匀细线、不遮角，按设计规则也不加投影（旧版那份副本有一层投影）。
- **让位用的是「按弹簧曲线缓动」，和旧版一样**，不是真的物理弹簧：中途改目标时从当前位置重新起一段 520 ms。旧版为 WebKit 松手前那个假的 `dragleave` 等 150 ms 的做法不用搬：GPUI 的拖动没有这个事件。
- **拖动时贴着两端不会自动滚动药丸行**（旧版贴边 40 px 内每秒最多滚 600 px），药丸多到放不下时要先滚好再拖，见「下一步」。
- **记号散开没有模糊。** 旧版药丸长出时，原来的记号放大成 2.8 × 1.6 倍、模糊 1.4 px、淡出；GPUI 不能模糊一个元素，这里只放大和淡出。
- **GPUI 拖动时什么都不算「指着」**（它的悬停在有拖动时一律为假）。所以标签坞自己记着「药丸在手里」来保持打开，松手时当作刚离开：等 260 ms，指针还在坞上就不收。别的东西在拖时（比如以后从侧栏拖一章过来）要撑开它，调用方传 `.held_open(…)`。
- **名字**：旧版的 `GlassSlider` 是多选一，在这里叫 `Segmented`；数值滑块旧版叫 `GlassRange`，这里叫 `Range`。F6 文档和监管里说的「数值滑块 `GlassSlider`」就是 `Range`。
- **多行输入照旧版的 `textarea` 做，有几处不一样**：旧版靠浏览器，有撤销、⌥← / ⌥→ 按词移动、⌥⌫ 按词删；这里都还没有（单行输入也没有），见「下一步」。旧版书名是 `<input>`、章节标题和梗概是自动长高的 `<textarea>`、标题用 JS 去掉换行；这里分别是 `TextField::bare()`、`TextArea::submit_on_enter()`、`TextArea`。旧版的保存时机（失焦时存、Esc 恢复原值）在宿主，组件只发事件。
- **面板图标按钮的悬停加深之前没生效。** 它的图标在建元素时就按父元素的字色定了颜色，那时还不知道指针在不在上面，所以悬停时只有底色变、图标不变深。现在把悬停色直接挂在图标上（GPUI 的 `svg` 在画的时候才取颜色），加深和危险色都生效了。
- **数字框的停用、读屏**：数字框整体是读屏里的「数值调节框」（SpinButton），上下限和当前值都报给读屏；两枚笔折本身没有单独的名字（旧版有「增大 / 减小某项」的读屏文案，要文案键，等 F6 的文案表）。

## 待协调

**2026-11-09 转轨道 2 后续：** M32 窗口验收发现 `Button::disabled` 已禁止点击并变灰，但原生 AX 仍报告 enabled，见 [M32 待协调第 5 条](../modules/m32-mcp.md#待协调)。由通用 dr-ui／GPUI 无障碍工作统一处理；不算本次四项交付的退回条件，也不为此解冻旧模块。

- **F6（外壳）换用 `TabDock`**（F6 下一轮做，dr-ui 这边已经有了；第二个里程碑列的那几样 F6 已经换完）：
  - `workspace/dock.rs` 的 `dock()` 换成 `TabDock::new("dock", 标签, ws.nav.active_index())`：每个标签 `DockTab::new(现在的 pill(…))`，分屏标签加 `.marks([两半的 DockMark::new(kind, 颜色).hollow(preview)], 焦点在哪一半)`；`.locked(ws.dock_locked)`，`.leading(…)` 放锁的 `IconButton`，`.trailing(…)` 放 `+`，`.on_change`、`.draggable`、`.map_pill` 原样搬过去。外面那层定位（标题栏高度、避开两个上角的 `lead` / `trail`）留在外壳。
  - 悬停和收回交给组件：`Workspace` 里的 `dock_hovered`、`dock_collapse`、`hover_dock()` 可以删，`kind_group` 换成 `dr_ui::components::dock::kind_family`。外壳现在用 `cx.has_active_drag()` 撑开药丸行；组件自己的药丸在手里时已经会撑开，只有别的拖动（以后从侧栏拖条目）也要药丸时才传 `.held_open(cx.has_active_drag())`。
  - `draggable` 的回调意思变了一点：现在是「落在药丸行上、它让出空位的那一位」，不再是「落在哪颗药丸上」，落回原位不回调；松在稿纸左右半边照旧由稿纸的 `on_drop::<DockDrag>` 接，药丸弹回原位。`ws.nav.reorder(from, to)` 不用改。
  - 外壳待协调第 3 条第一项（`PillGroup` 收尾那几帧要帧）是提醒，不用改；那段过渡本来就短，结束就停帧。
- **F4（编辑器）与组字**：dr-ui 已改用 `gpui-ime`。两处请 F4 看一眼：
  - 编辑器只在失焦时丢弃拼音；dr-ui 的输入框切到别的应用或窗口（窗口不再是活动窗口）时也丢弃。要不要统一，由 F4 定；dr-ui 这样做是因为切应用回来时框里留着一段没人管的拼音最难懂。
  - macOS 上，GPUI 在把鼠标按下交给界面之前，先交给输入法的 `handleEvent:`。点别处的时候，有的输入法会在这一下自己把拼音（或当前候选）上屏，这时框还有焦点，上屏的字会被收下，失焦规则管不到。编辑器也一样。要真实输入法矩阵确认；如果要拦，得在 GPUI 里改（F4 的 GPUI 补丁台账）。
- **M01、M02、M03 接入新的输入组件**（各模块自己做，用法写在共享笔记 `f5-ui-interface.md`）：
  - M02 原地改书名：`TextField::bare()` 一直显示在书名的位置，外面那层定好 34 px 的正文字体；`Submitted` 存并失焦，`Cancelled` 放回原名并失焦，`Blurred` 存（旧版就是失焦存）。本书简介换成 `TextArea`。
  - M03 章节页：标题用 `TextArea::submit_on_enter()`，`Submitted` 时存并把光标放进正文开头（`gpui-prose` 那边的接口）；梗概用 `TextArea`。新建章节时标题全选用 `select_all_text`。标题最后一行按 ↓ 现在是到结尾，要不要改成进正文，由 M03 定，dr-ui 可以加一个回调。
  - M01 书卡的字纸篓：`PanelIconButton::new(…, Icon::Trash).danger()`。
- **F6 的快捷键**：`keymap::apply` 清空后调的 `dr_ui::input::field::bindings()` 现在也包含多行输入的键（各在自己的键上下文里），外壳不用改；以后可以改调同一份的新名字 `dr_ui::input::bindings()`。
- **界面文字的中文禁则（M09 等）**：GPUI `v1.27.0` 的换行不避行首标点（M09 历史快照的摘录里「，」落在行首）。dr-ui 的 `text::wrapped` 按编辑器的规则换行，并认外面的 `line_clamp` / `text_ellipsis`；dr-ui 自己的悬停卡摘要、空状态那句话、对话框副标题已经换上。各模块把多行的界面文字从 `.child(文字)` 改成 `.child(dr_ui::text::wrapped(文字))` 即可，已知的几处：
  - M09 `dr-view-history/src/dialog.rs` 的摘录（`line_clamp(2)`）；
  - M02 `dr-view-home/src/view.rs` 845 行附近（`line_clamp(2)`）；
  - M01 `dr-view-shelf/src/view.rs` 1076 行附近（`line_clamp(2)`）。
  
  不想逐处改的话，根本的修法是给 GPUI 的 `LineWrapper` 打补丁接上同一套规则（F4 的 GPUI 补丁台账）。
- **F6：翻页叠化交给页面，删掉 `repaint_turning`。** `stage.rs` 的 `PageTurn::new` 换成 `PageTurn::with_level(id, 页键, \|键, 透明度, w, cx\| …)`，把透明度一路传到编辑器：章节和全书编辑器自己画 `ProseEditor::element`，要 F4 给 `ChapterEditor` / `BookEditor` 一个「这一帧在这个透明度下画」的入口（里面换成 `ProseEditor::element_at_opacity`）。翻页那几帧每帧都会重画一次，翻完再按 1 画一次，所以缓存视图不会留在开头那帧的淡色。
- **M01：表单梗概和本书简介换成 `TextArea::framed`**，删掉 `dr_view_shelf::frame::area`（M02 的本书简介 `.framed(4.0)`）。
- **M11 类目、M13 故事线：色标换成 `ColorSwatch`**（`.mark(Kind::Category)` / `.mark(Kind::Storyline)`，`on_pick` 里 `category.update` / `storyline.update` 写 `color::hex(颜色)`）。设置里的强调色、光标色、实体链接分类色以后也用它（`.show_value()`）。
- **F7（平台）：取色器的系统调用放在 dr-ui 里。** 和输入法的「丢弃拼音」一样，GPUI 没有取色面板的接口，dr-ui 直接在窗口的平台句柄上调：macOS 用运行时注册的小类接 `NSColorPanel` 的动作，Windows 的 `ChooseColorW` 在单独线程上开、以窗口为主人（和 GPUI 开文件对话框一样）。Windows 那段只在本机单独做了类型检查（gpui 的 Windows 构建脚本在 Mac 上跑不了），要 CI 真编译；工作区的 `windows` 依赖为它加了 `Win32_UI_Controls_Dialogs`。F7 以后要把平台对话框收到 dr-platform，可以连它一起搬。
- **F7：反馈对话框加回 ✕ 和点雾。** `Dialog::new(…).on_close(关).on_mist(\|w, cx\| 没写字时才关)`：✕ 总是关，点雾只在消息框是空的时候关（旧版的 `closeOnBackdrop`）。
- **F7（打包）与字体**：已接上。`next/script/bundle-mac` 拷完可执行文件后调用 `crates/dr-ui/script/install-fonts "$APP/Contents/Resources"`（缺字体时它报错并说明怎么生成）；以后的 Windows 安装包同样把字体放进可执行文件旁边的 `fonts/`。
- **CI**：`next.yml` 在编译前生成字体并缓存，缓存键是 `provenance.json` 和生成脚本的哈希（每个平台各一份）；测试步骤设了 `DR_UI_REQUIRE_FONTS=1`。Windows 上用 `tar` 还是 `7z` 解 7z 没有实测；dr-ui 新加的 Windows 输入法调用也是第一次在 CI 上真正编译。
- **右键**：dr-ui 没有任何右键菜单组件，也没拦截右键。

## 里程碑状态

| # | 里程碑 | 状态 |
| --- | --- | --- |
| 1 | 令牌：颜色、字号、间距、圆角、动效 | 完成 |
| 2 | 字体，中文显式指定 | 完成：构建产物，不进 git；应用包里怎么放见「待协调」 |
| 3 | 组件：按钮、开关、分段、筛选片、药丸与水波、下拉、菜单、悬停卡、浮层与对话框、通知药丸、空状态、加载 | 完成；多选一窄时收起未做 |
| 4 | 单行输入（组字状态机独立） | 完成最小可用版；没有撤销、按词移动（多行输入有双击选词） |
| 5 | 砂笔：图标着色、记号、画框、读数，出现消失都有过渡 | 完成；类目的九宫格框（`frame-box.png`）留给用到它的视图 |
| 6 | 过渡：翻页叠化、重冰推进、药丸组水波 | 完成 |
| 7 | 样张，浅深色，离屏截图 | 完成 |
| 8 | 测量 | 完成，见上 |

第二个里程碑（收 F6 拼的件）：

| # | 内容 | 状态 |
| --- | --- | --- |
| 1 | `Segmented` 的 `.motion(…)`、`.report_selected()`（另加 `.font`、`.text_size`，Panel Tab 要结构字和 `label` 字号） | 完成 |
| 2 | cell 的悬停环做成组件 `SandCell` | 完成 |
| 3 | 数值滑块 `Range` 和旁边的数字框 `NumberField` | 完成 |
| 4 | `IconButton` / `PanelIconButton` 的 `.label()`；`dwell::DOCK_COLLAPSE`；`PillGroup` 能拖 | 完成；顺手给 `Button`、`Segmented`、`PillGroup`、`SandCell` 也设了读屏角色和名字 |
| 5 | 组字换成 `gpui-ime` | 第三个里程碑完成 |
| — | 修了上一轮的两处毛病：悬停卡、菜单的圆角外偶尔露出方角；截图压缩把故事线颜色压成了一种蓝 | 完成 |

第三个里程碑（11-08）：

| # | 内容 | 状态 |
| --- | --- | --- |
| 1 | 单行输入改用 `gpui-ime` 的 `LineComposer`，删掉 dr-ui 的 `Composer` | 完成；dr-ui 只留字素边界和系统那一下 |
| 2 | 失焦统一为「清掉 + 让系统丢弃」 | 完成：macOS `discardMarkedText`、Windows `ImmNotifyIME(CPS_CANCEL)`；失焦后迟到的上屏不收；Windows 那段只在本机做了类型检查，CI 上真编译 |
| 3 | F6 第二个里程碑待协调里给 F5 的：标签坞整个做成组件（小点长成药丸、其余药丸让位、拖离收拢） | 完成：`TabDock`；`PillGroup` 有了让位、收拢、落位弹簧和长出；另一条是提醒，不用改 |

第四个里程碑（11-08，从 main `15299820`）：

| # | 内容 | 状态 |
| --- | --- | --- |
| 1 | 无边框的单行输入，字号字重跟着外面的字走（M02 原地改书名，以后章节标题） | 完成：`TextField::bare()` |
| 2 | 无边框的多行输入（本书简介、章节梗概、自动换行且回车进正文的章节标题） | 完成：`TextArea`，`.submit_on_enter()` 给标题；中文断行用 `prose-linebreak` |
| 3 | 悬停时变危险色的图标按钮（书卡的字纸篓） | 完成：`PanelIconButton::danger()`；顺手修了面板图标按钮悬停加深不生效 |
| 4 | 查 G7：缓存视图里的元素从读屏树掉出去 | dr-ui 没有缓存视图，碰不到；写了以后谁要缓存时怎么做 |
| 5 | 组件放进样张，用法写进共享笔记 | 完成：样张多了「输入」页；共享笔记 `f5-ui-interface.md` |

第五轮（11-08，从 main `1652a95e`）：

| # | 内容 | 状态 |
| --- | --- | --- |
| 1 | 对话框分开「点 ✕」和「点雾」 | 完成：`Dialog::on_mist`；不给时点雾和 ✕ 一样（已有的对话框不变） |
| 2 | 界面文字换行避头尾 | 完成：`text::wrapped`，dr-ui 自己的多行文字已换；各模块的几处见「待协调」 |
| 3 | M03 章首章末 | 完成：新 crate `dr-view-page`，见 [m03-page.md](../modules/m03-page.md)；dr-ui 加了 `tokens::page`、`SandCell::icon` / `dense`、`AreaEvent::PastEnd` |

第六轮（11-08，从 main `60d510a6`，先合进了 F4e 第四批 `87206943`，监管说下一批对一遍）：

| # | 内容 | 状态 |
| --- | --- | --- |
| 1 | M03 接上 F4 的 `ActPage` 和构想页 | 完成：扉页「第一幕 / 幕名 / 干笔 / 9 章 · 3.3k 字」，构想页的标题和梗概；见 [m03-page.md](../modules/m03-page.md) |
| 2 | `PageTurn` 把叠化进度交给子元素 | 完成：`PageTurn::with_level`；外壳和编辑器那头见「待协调」F6 |
| 3 | 带框的多行输入 | 完成：`TextArea::framed(行数)` |
| 4 | 取色器 | 完成：`ColorSwatch`，点开系统的取色板（macOS 在本机真开过一次、颜色回得来；Windows 单独做了类型检查） |
| 5 | M25 书架封面与写作热力图 | 完成：新 crate `dr-view-shelf-art`，十四种画风逐行照旧版移植并和旧版逐张对照，热力图、近 30 天砂条、换画风按钮；见 [m25-shelf-art.md](../modules/m25-shelf-art.md)。放进书架是 M01 的事 |

第七轮（11-08，从 main `2eb865fa`）：

| # | 内容 | 状态 |
| --- | --- | --- |
| 1 | `format::compact` / `grouped` 挪进 dr-i18n | 完成：`dr_i18n::number`，书架、书架的画、作品主页、导入、故事线页、统计、页眉都改用它；统计的带符号版也已收进 `grouped_signed`（轨道 2）；要素面板不再需要依赖书架 |
| 2 | M24 字海、加载与首次体验 | 完成组件和流程：新 crate `dr-view-sea`（字海、整窗等待、首次运行、样书落位、导览）、`dr-samples`（两本内置样书，从测试工具里搬出来，种子摘要不变）；见 [m24-sea.md](../modules/m24-sea.md)。放进外壳和书架要 F6 开登记口、M01 改书架，接法写在那份文档里 |

## 下一步建议

1. F6 下一轮换用 `TabDock`（见「待协调」）；M01、M02、M09 把多行界面文字换成 `text::wrapped`。
2. 输入框还差的：撤销、按词移动和删除（⌥← / ⌥→ / ⌥⌫）、进读屏树（角色加文字段，参照编辑器的 `input/a11y.rs`）。
3. 标签坞还差的几样：关掉一个标签时它的药丸缩回记号宽、两边合拢（旧版 `dock-leave.ts`）；按可用宽度分配药丸宽度（旧版 120–320 px 按比例）；拖着贴近两端时自动滚动；键盘焦点落在记号上时也长出药丸。
4. 补完 `Segmented` 放不下时收成单个 tab、`Select` 多于 8 项时的搜索框、多选一的交接键（Super View 切换器用）；设置注册表的颜色项用 `ColorSwatch`。
5. 玻璃控件的键盘焦点（`focus-visible` 与悬停同效）设置页和「全部项目」那一行 2026-12-29 做了（`dr_ui::walk`，见上面「Tab 走遍一处的控件」），别处还没有；`Range` 一直这样（键盘焦点在上面时晕出圆玻璃）。
6. 输入法矩阵第 8 项（单行输入）请作者手测：标题、搜索、设置三种框，加上多行的简介和会换行的标题，各在系统拼音、搜狗、微信输入法下组字、选中替换、组字中点别处和切应用；看点别处时拼音是被丢掉还是被输入法自己上屏了（见「待协调」F4 第二条），以及多行里候选窗是不是贴着组字的那一行。

## 代码位置

都在 `next/crates/dr-ui/`：

| 位置 | 内容 |
| --- | --- |
| `src/tokens/` | 颜色（`color.rs`）、字号间距圆角（`metrics.rs`）、动效（`motion.rs`） |
| `src/theme.rs` | 外观、主题设置、强制深浅色 |
| `src/fonts.rs`、`assets/fonts/`（`provenance.json`、`OFL-1.1.txt`）、`script/build-fonts.py`、`script/install-fonts` | 找字体与加载、钉住的来源与许可、生成脚本、拷进应用包 |
| `script/shrink-pngs.py` | 截图压成 256 色 |
| `src/assets.rs`、`assets/icons/`、`assets/sand/`、`assets/glass/` | 资源（从 `src/assets/design/` 拷来，来源见 `ASSET_PROVENANCE.md`）与 `AssetSource` |
| `src/glass/` | 玻璃的状态（`state.rs`）和画法（`paint.rs`），平色底的声明 |
| `src/sand/` | 图标、记号、砂笔框（`stroke.rs` 是旧版 `lib/sand-frame.ts` 的移植）、读数 |
| `src/components/` | 组件；`dock.rs` 是标签坞，`reorder.rs` 是拖动让位、落位的几何（纯函数），以及一行先后变了时的让位滑动（`Glide`）；`paper.rs` 是条目页的白纸和纸片，`traces.rs` 是砂笔小控件（r1204） |
| `src/text.rs` | 按中文规则换行的界面文字（`wrapped`），以及多行输入共用的分段排版 |
| `src/selectable.rs` | 能选、能复制的只读文字和一个视图的选区（`selectable`、`TextSelection`，2026-12-17） |
| `src/rich_text.rs` | 轻量只读富文本渲染器（`rich_text`），直接基于 `text::shape`（保留 `prose-linebreak` 避头尾断行），支持 `.font_family` 与 `.paragraph_spacing` 跟随 Entry Prose 外观，柔底引用块（`radius::MD`、无左竖条）、三类列表（砂笔任务框）、行内代码/高亮底色均与 `dr_editor::decor::block_style` 对齐，支持可点击实体/网页链接（审阅与素材批注卡共用） |
| `src/input/` | 单行输入（`field.rs`，含无边框的 `bare`）、多行输入（`area.rs`：排版、断行、上下移动、软换行处的光标）；`ime.rs` 是 `gpui-ime` 之外的两样：字素边界、让系统丢弃拼音 |
| `src/transitions.rs` | 翻页（`with_level` 把透明度交给页面）、推进 |
| `src/components/color.rs` | 色标和系统取色器（macOS `NSColorPanel`、Windows `ChooseColorW`） |
| `src/anim.rs` | 补间、截图时冻结时钟、只在动的时候要下一帧 |
| `examples/gallery/` | 样张、离屏截图与测量 |
| `tests/` | 单行和多行输入、悬停卡、取值控件（Panel Tab、滑块、数字框、拖药丸）、标签坞、对话框的两个关闭回调、界面文字换行、翻页透明度、色标、让位滑动（`tests/reorder.rs`）、砂笔小控件和纸（`tests/traces.rs`）的行为测试 |
