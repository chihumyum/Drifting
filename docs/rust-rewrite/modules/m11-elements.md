# M11 要素与分类

> 2026-11-15 夜里（内核 v5 DW）：`BookV3::manuscript_number` 去掉了（App 不给条目编号），下面说的「按编号排」只是当时的记录。

2026-11-08，分支 `chihumyum/m01-shelf-home-3bf938`。第一个里程碑在 main `1652a95e` 之后（已合进 main `60d510a6`）；第二个里程碑（对话框、⋯ 菜单的几行、左栏要素面板）在 `60d510a6` 之后（已合进 main `77a957d3`）；第三轮在 `77a957d3` 之后：⋯ 几行经外壳的 `pages::add_page_menu` 登记，左栏面板经 F6 第七轮的 `pages::add_left_panel` 挂进外壳（F6 的提交 `3be7018a` 合进了这个分支）。计划见 [modules.md 的 M11](../modules.md)。代码在 `next/crates/dr-view-elements/`；外壳里只加了一个挂接点（见「外壳里改了什么」）。旧版是 `ElementEditorView.tsx`、`CategoryEditorView.tsx`、`KvEditor.tsx`，产品规则见 components.md 的「实体编辑器」。

## 一句话

打开一个要素，正文上面是它的页眉、名字、别名、一句话概述和「记 · 传」的节头，正文下面是「字段」，都能直接改、照旧版的时机保存；打开一个类目，正文上面是页眉、大的折角记号和名字、要素数和色标、「札记」的节头，正文下面是「要素清单」，可以按「已填写 / 未填写」筛。第二个里程碑加了要素页 ⋯ 菜单里的「更改类目」「更改分组」「删除要素」和类目的「删除类目」，以及左栏的要素面板（紧凑索引 / 名称列表、排序、折叠、分组、类目的「+」）；第三轮把这几行登记进外壳的 ⋯ 菜单，面板挂进外壳的左栏。关联、补丁、两种模版、引用、帮手改字段的演示还没做（见「还没做的」）。

### 第二个里程碑（大白话）

- **提醒和对话框走外壳的模态层**（`dr_shell::dialogs::show` / `hide`）。整个程序一个要素对话框（`dialogs.rs`），一次一个：名字或别名被占的提醒、更改类目、新建类目、分组、删除要素、删除类目。打开时光标给它；Esc、点雾或它自己的按钮关掉，外壳把光标还给页面。对话框开着时，工作区的快捷键都不响（外壳的规矩）。
- **更改类目**（宽 360）：每个类目一行（记号和名字，当前的加粗、行尾一个勾），最后一行强调色的「+ 新建类目…」。点一个类目就搬过去、关掉。「新建类目…」换成一个输入名字的对话框，回车或「创建」就建好并把要素搬进去；名字空着什么也不做。
- **分组 · 类目名**（宽 420）：上面一个输入框（光标在里面），下面「（不分组）」、这个类目已有的分组（按拼音，当前的加粗带勾，输入的字会筛它们）、输入的是新名字时最后一行「新建分组「沈家」」。回车就用输入的名字（空着就是不分组）。
- **删除**：旧版的通用确认框（`requestConfirmation`）：标题「确认」，正文是旧版那句「删除要素「沈知微」？」（类目是「删除类目「人物」？」，空一行再一句「这个类目下的要素会移到「未分类」……」），「取消」在前、危险色的「确认」在后。确认后要素进废纸篓，外壳自己关掉它的标签；类目进废纸篓，它的要素都变成未分类。失败照旧版弹「删除要素失败，请重试。」之类。
- **⋯ 菜单的几行**（`menu.rs`）：要素页「更改类目」（类目记号）、「更改分组」（文件夹）、细线下面危险色的「删除要素」（字纸篓）；类目页只有「删除类目」。每行就是打开上面对应的对话框。第三轮：`menu::register` 在 `dr_view_elements::init` 里把这几行交给外壳（`pages::add_page_menu`），外壳的 ⋯ 菜单和章节面板的悬停卡读的是同一份清单：「分享」在前，这几行在中间，然后「历史快照…」，危险行在最后、细线下面。「更改类目」那行就是类目的折角记号（F6 第七轮让菜单行收 `RowIcon`）。
- **左栏要素面板**（`panel.rs`，照旧版 `ElementPanel`）：
  - **头一行**：「3 类 · 24 要素」，点它在紧凑索引和名称列表之间切换；右边要素全景、展开 / 折叠全部（有折着的就全展开，否则全折上）、排序菜单（「排序类目内要素」：按字母顺序 / 按创建时间；「外层类目」：同样两种）、「新类目」（建一个叫「New Category」的类目，颜色在六种故事线色里挑一个，不跳过去，照旧版）。
  - **顺序**：类目按名字（中文按拼音，数字按数值、不分大小写，和 dr-editor 排名字同一个 ICU 排序），名字正好是 `others` 的放最后，「未分类」（有要素没类目时才有）放在最最后；或者按创建时间新的在前。类目里先是有名字的分组（按名字），再是不在分组里的要素。新旧两版的 id 都是 UUID v7，id 的先后就是建立的先后，「按创建时间」直接按 id 排。
  - **名称列表**：类目头（折叠箭头、类目记号、结构字的名字、「· 7」，指针下出一个 +；点名字打开类目页）；要素是侧栏格子（要素记号取类目颜色、名字、等宽的日期：今年写「11/08」，往年「25/12/31」，面板窄于 200 px 不写）；分组头（一小横、名字、「· N」，指针下一个 +，双击原地改名，改的是这个分组里每个要素的分组名）。
  - **紧凑索引**：每个类目一圈类目颜色的砂笔框，名字写在切进框里的一块底色上，右边一个 +；要素是一块块会换行的小格，宽度跟着名字长短（80 到 172 px），选中的那块一圈砂笔；2026-12-04 作者定：172 px 放不下的名字不再截断加「…」，自己占一整行、在行里折行，短名字照旧并排（格式 5 左栏的紧凑索引，见 [K4](k4-panel-fill.md)；和 0.1 不一样了）；分组是一个细线框。折上的类目框淡出；空类目一直折着、没有折叠箭头。
  - **类目的 +**：浮出「新增至「人物」」的小菜单：「新建要素」（建一个叫「New Element」的要素，打开它）、「新建分组…」（换成一个小表单：分组名称、已有同名时强调色的「已有同名分组。」、「返回新增菜单」和「创建并打开首个要素」）。
  - 单击预览、双击留下，和别的侧栏一样。
  - `make_panel` 给出列表和头一行两个视图。第三轮外壳有了挂接点（F6 第七轮 `pages::add_left_panel`）：`dr_view_elements::init` 登记「左栏的『要素』由这个面板画」，外壳每一半第一次显示这个标签时做一个、一直留着，头一行放在标签下面那一行，外壳自己那份要素列表就不画了。
- **作品主页不再自己记「最近打开」**：外壳换前台页面时已经调 `recent.touch`（F6 第五轮），主页那段删了，测试照样过。

## 做了什么（大白话）

1. **挂在正文的上下。** 要素页、类目页本来就是外壳打开的编辑器（正文是它们的「记 · 传」「札记」）。dr-editor 留了在正文上下放东西的位置（`PageChrome`，跟着正文一起滚）；外壳打开这两种页的编辑器时，问一下有没有模块要往上放东西，M11 就把自己的两块交给它。
2. **要素页，正文上面**（照旧版 `elem-overview`）：
   - **页眉**：等宽小字「要素 · （折角记号）人物」，有分组时「人物 - 分组名」；没有类目就只写「要素」。下面一条点线。
   - **名字**：正文字体 38 px、中等字重，没有框，会换行。回车离开，Esc 放回原来的名字再离开，离开就保存；空的或没改不写（框里空着时显示「未命名要素」）。名字和另一个要素的名字或别名撞了（不分大小写），弹出旧版那句「无法重命名：“陆远舟” 已被要素「陆远舟」使用（名字或别名冲突）。」，框里放回原来的名字。
   - **别名**：平的字，用「·」隔开；指针下的那个出一圈侧栏格子的细玻璃环和 ×，点 × 去掉。末尾是一个不装框的输入（没有别名时占位字「添加别名」，有了以后「别名」）：回车或离开就加上，Esc 清空。和自己已有的重复就什么也不做；被别的要素占了，弹出「无法添加别名：“远舟” 已被要素「陆远舟」使用。」
   - **一句话概述**：正文字体小两号、次一级的墨，回车换行，Esc 放回原文，离开就保存（不去掉首尾空白，照旧版）。
   - 下面一条细线，然后是「记 · 传」的节头（结构字 16 px，下面一条点线）。正文就是编辑器。
3. **要素页，正文下面：「字段」**（照旧版 `KvEditor`）：
   - 节头右边是文字按钮「+ 新增字段」：在末尾开一行，把光标放进字段名；末尾已经有一行空的，就只把光标放进去。
   - 每个字段一张静止细玻璃线的输入片，不垫底：左边字段名（等宽 12 px，140 px 宽），右边内容（正文字体 14 px，会换行）。光标在里面时整片是静止的选中玻璃；× 在指针下或光标在里面时出现。
   - 离开字段名或内容就保存这一个字段；名字和内容都清空再离开，这个字段就删掉；× 马上删掉。顺序不变。没有字段时写旧版那句「尚无字段。新建要素时，所属类目的「字段模版」会自动填入」。
4. **类目页，正文上面**（照旧版 `CategoryEditorView`）：
   - **页眉**：「类目 · （记号）人物 · 11 要素」。
   - **名字**：左边一个放大到 30 px 的折角记号（类目自己的颜色），右边名字，规则同要素的名字。
   - **两行读数**：等宽小字「要素数」「色标」，右边「11 个」（斜体）和 F5 的色块（`ColorSwatch`，28 px 的圆形玻璃，里面是类目的颜色）。点它打开系统的取色器（Mac 上是系统的颜色面板，Windows 是系统的颜色对话框），从类目现在的颜色开始；拖着选的时候页上的记号和色块马上跟着变，停下 0.3 秒才经 F3 的 `category.update` 存成 `#rrggbb`，所以选一次颜色是一步撤销。
   - 「札记」的节头，正文就是编辑器。
5. **类目页，正文下面：「要素清单」**（类目里有要素时才出现）：
   - 节头右边等宽「11 个」；下面多选一「全部 11 / 已填写 11 / 未填写 0」。「已填写」是有概述或者正文有字（正文的字数取派生索引）。
   - 每个要素一行：记号（正文没字是空心的），「E.」加四位编号，名字（正文字体 17 px）和两行概述（斜体；没有概述写「尚未填写概述」），右边一个「· / —」加「概述」的小标，指针下出现一个斜箭头。单击预览，双击留下，和侧栏一样。
6. **数据从哪来、到哪去**：读的是外壳那份书目快照（`dr_shell::book::Book`，书一变外壳就重读）；写走 F3 的 `element.update`（名字、别名、概述、字段）和 `category.update`（名字），都在后台线程。写完以后 F3 报书变了，外壳换上新快照，页面跟着变。帮手或另一个窗口改了，也这样跟过来；但**光标在哪个框里，那个框就不被换掉**，作者正在打的字不会丢（作品主页书名的那个教训）。
7. **文案**全是旧版九种语言的原话（`elementEditor.*`、`categoryEditor.*`、`kvEditor.*`、`storylineEditor.labels.color`、`storylineEditor.filters.all`）。

**要作者定的事：没有。**

## 截图

2 倍像素、1280×800、256 色，dr-testkit 的《慢钟》，左栏开在「要素」。离屏截图里没有指针，所以别名和清单行上悬停才出的 ×、箭头看不到。

| 画面 | 浅色 | 深色 |
| --- | --- | --- |
| 要素页（沈知微） | [element-light](m11/element-light.png) | [element-dark](m11/element-dark.png) |
| 光标在一个字段里 | [element-field-light](m11/element-field-light.png) | [element-field-dark](m11/element-field-dark.png) |
| 别名被别的要素占了 | [element-alert-light](m11/element-alert-light.png) | [element-alert-dark](m11/element-alert-dark.png) |
| 类目页（人物） | [category-light](m11/category-light.png) | [category-dark](m11/category-dark.png) |
| ⋯ 更改类目 | [element-category-light](m11/element-category-light.png) | [element-category-dark](m11/element-category-dark.png) |
| ⋯ 更改分组（输入了一个新名字） | [element-group-light](m11/element-group-light.png) | [element-group-dark](m11/element-group-dark.png) |
| ⋯ 删除要素 | [element-delete-light](m11/element-delete-light.png) | [element-delete-dark](m11/element-delete-dark.png) |
| ⋯ 菜单（分享、更改类目、更改分组、历史快照…、删除要素） | [element-menu-light](m11/element-menu-light.png) | [element-menu-dark](m11/element-menu-dark.png) |
| 要素面板 · 紧凑索引（单独的 300 px 窗口） | [panel-compact-light](m11/panel-compact-light.png) | [panel-compact-dark](m11/panel-compact-dark.png) |
| 要素面板 · 名称列表 | [panel-list-light](m11/panel-list-light.png) | [panel-list-dark](m11/panel-list-dark.png) |

要素页、类目页的截图里，左栏就是挂进外壳的这个面板（紧凑索引）。两张「要素面板」的截图另开一个和侧栏一样宽的窗口，好把两种视图都拍下来。

```bash
cargo run -p dr-view-elements --features capture --example elements-capture -- ../docs/rust-rewrite/modules
```

## 对照旧版

| 旧版 | 新版 |
| --- | --- |
| 要素：页眉、名字、别名、概述、「记 · 传」、正文 | 有 |
| 要素：字段（KvEditor） | 有 |
| 要素：关联（ReferencesPanel 的关联节、关联选择器） | M17 做了（`dr-view-relations`），2026-11-08 挂在要素页「字段」下面，见 [m17-relations.md](m17-relations.md) |
| 要素：补丁 | 没有：F3 还没有补丁的命令（见「待协调」） |
| 要素：设定图（右下角的图片入口） | 没有，第二个里程碑 |
| 要素：帮手改概述、改字段的演示（FieldReview） | 没有，阶段 5 |
| 要素：⋯ 菜单的更改类目、更改分组、删除要素 | 有（外壳的 ⋯ 菜单和章节面板的悬停卡） |
| 类目：页眉、记号和名字、要素数、色标（点开系统取色器） | 有 |
| 类目：札记 | 有（正文） |
| 类目：要素模版、字段模版 | 没有：F3 还没有改模版的命令 |
| 类目：要素清单和筛选 | 有 |
| 左栏要素面板：紧凑索引 / 名称列表、排序、折叠、分组、「+」菜单 | 有（挂在外壳的左栏） |
| 左栏要素面板：悬停卡 | 没有（见「还没做的」） |
| 目录栏（概述、传、字段……） | 有（2026-11-16 内核 v5 OL）：外壳的大纲栏第一级列条目页上的模块，按页上的先后写模块名，正文的 H1/H2/H3 挂在各自模块下面；见 [f6-shell.md](../foundations/f6-shell.md) 末尾「内核 v5 · OL 大纲按模块列」 |
| 右栏统计的「要素坐标」「被引用 / 引用其他」 | 没有：要 F3 的引用查询 |
| 九种语言 | 有（全是旧版的字符串） |
| 深色、浅色 | 截图两套都有 |

## 和旧版不一样的地方

- **提醒用对话框，不用系统的 alert。** 标题写「Drifting」（系统 alert 的标题就是程序名），正文是旧版那句话，一个「关闭」按钮。浮在页面上、带雾，Esc 或点雾也关。
- **四位编号取 id 的后四位。** 旧版取前四位；新版的 id 是 UUID v7，前几位是时间，一本书里的要素都一样（截图里第一版全是「E.019A」），后四位是随机的，才分得开。
- **类目改成重名会加「 2」。** F3 的 `category.update` 这样做；旧版允许两个类目同名。
- **选颜色时停下才存。** 旧版的 `<input type="color">` 拖着选时每变一次就存一次；新版每次变化马上显示，停下 0.3 秒才存（`dr_view_elements::swatch::SETTLE`），一次选色是一步撤销，不是几十步。类目页和故事线页都是这样。（这是当时的样子。2026-12-17 对过代码：格式 5 里只有泳道条目的页（`storyline.rs`）还能选颜色，它每变一次就存一次；`swatch.rs` 的 `Picked` 现在没有页在用。）
- **字段是一行一行存的。** 旧版离开任何一个框就把整张字段表写回去；新版只写这一行（F3 的 `put_fields` / `remove_fields` 按字段 id 改），效果一样，另一台设备同时改了别的字段也不会被盖掉。新开的一行存进去以后，等 F3 的新快照回来认领它的 id，在这之前不会再存第二次（不会多出一个重复的字段）。
- **离开名字框以后光标去了工作区**（旧版是让输入框失焦，焦点落到页面上）。
- **四句旧版没翻译的话换成了意思一样的旧版字符串**：旧版中文里「更改类目」对话框的标题（`elementEditor.category.change`）、新建类目对话框的标题、占位字和按钮还是英文（Change Category、New Category、Category name…、Create）。这里用 ⋯ 菜单的「更改类目」、左栏的「新类目」、「未命名类目」和「创建」（`storyGraph.edge.create`）。
- **名字排序用 ICU 的中文排序**（拼音，数字按数值，不分大小写），和 dr-editor 排名字一样。旧版是 WebView 的 `localeCompare`，跟着系统语言；作者的系统是中文时两者一样（汉字在拉丁字母前面）。
- **名称列表的类目头不吸顶**；旧版滚动时类目头停在上面。
- **面板的悬停卡、帮手改动记号没做**（见「还没做的」）。

## 外壳里改了什么

第三轮没有改外壳：⋯ 几行和左栏面板用的是 F6 的 `add_page_menu`（第六轮）和 `add_left_panel`（第七轮）。第一个里程碑一共三处，都只是挂接点：

1. `dr-shell/src/pages.rs`：加 `pages::add_page_chrome(cx, |target, ws, window, cx| Option<Rc<dyn PageChrome>>)`（模块登记「这种页的正文上下放什么」，第一个回答的算）和内部的 `chrome_for`；文件开头的说明加了一段。
2. `dr-shell/src/workspace/editors.rs`：建单篇编辑器以后、`set_title` 那一处，拿这一页的目标问一下 `chrome_for`，有就 `set_chrome`（共 8 行）。
3. 应用：`app/drifting/src/main.rs` 在 `dr_view_home::init` 后面加 `dr_view_elements::init(cx)`，`Cargo.toml` 加依赖一行。

另外：`next/Cargo.toml` 加成员和依赖各一行；`xtask/src/gates/layers.rs` 把三个新的界面 crate（书架、主页、要素）明写进层级表；`dr-i18n/keys.txt` 加了 30 个旧版的键，跑了 `sync-locales.py`。

## 接口（给别的模块）

| 谁 | 接口 |
| --- | --- |
| 应用 | `dr_view_elements::init(cx)`，在 `dr_shell::init` 之后调一次（页的上下、⋯ 几行、左栏面板、对话框都在里面登记） |
| ⋯ 菜单 | `menu::register(cx)`（`init` 调）；`menu::rows(&target, cx)` 是这几行本身 |
| 左栏 | `make_panel(ws, cx)`；`sidebar_panels(cx)` 是外壳左栏正在用的面板（测试、调试桥） |
| 别的页面想在正文上下放东西（M03 章节页、故事线、素材） | `dr_shell::pages::add_page_chrome`：对自己的页返回 `Some(Rc<dyn PageChrome>)`，别的页返回 `None` |
| 测试、调试桥 | `dr_view_elements::{element_page(id, cx), category_page(id, cx)}` 拿到打开着的页的视图；`ElementHead::{fields, remove_alias, alert}`、`Fields::{rows, add_row, remove}`、`CategoryHead::name_field`、`CategoryEnd::{elements, set_filter, filter, words_read}` |
| 第二个里程碑（关联、补丁、面板） | 关联节放在 `Fields` 后面（`lib.rs` 的 `Chrome.end` 换成一个竖排的视图）；数据读法见 `data.rs` |

## 测试

`cargo test -p dr-view-elements`：单元 3 个（拼音和数字的排序、小格宽度、日期写法），GPUI 测试平台上用 dr-testkit 生成的《慢钟》（经 F3 读写）的 19 个（其中 4 个是 M13 故事线页的）。

要素页和类目页（`tests/pages.rs`，10 个）：

- 打开沈知微的页：名字、概述是存着的值；三个字段的名字和内容和 F3 一样、顺序一样；这一页是外壳打开的编辑器（页头是模块挂上去的）。
- 名字：离开就保存；改成「陆远舟」（别的要素的名字）弹出提醒、框里放回原名、F3 里没变；Esc 放回存着的名字。
- 别名：回车加上；加「远舟」（陆远舟的别名）弹出提醒、没加上；× 去掉「知微」。
- 概述：两行的概述离开就保存，换行原样存。
- 字段：「新增字段」开一行、光标在字段名里；填好离开就存进 F3，这一行认领了新字段的 id、没有多出重复的；改第一行的内容离开就存；× 删掉一个；名字和内容都清空再离开，这个字段也删掉。
- 类目页：名字是「人物」；清单就是这个类目的要素，样书里每个人物都填写了；切到「未填写」；改名离开就存进 F3。
- 类目页的色标：点它打开取色器（测试换上自己的取色器，`color::set_color_picker`），从类目存着的颜色开始；选一个颜色，停下以后 F3 里就是它。
- ⋯ 菜单照外壳列的样子（`page_actions`）：「分享」，「更改类目」「更改分组」，「历史快照…」，最后「删除要素」，危险的那行在最后；「更改类目」带类目记号；从外壳的这一行点「更改类目」，点「地点」就搬过去；「新建类目…」输入「故人」回车，建好并搬进去。
- 分组对话框：光标在输入框里；输入「沈家」回车就是这个分组；空着回车就是不分组；Esc 关掉不改。
- 删除要素（旧版的「确认」框）：Esc 不删；确认后进废纸篓，外壳关掉它的标签；类目页的 ⋯ 最后一行是「删除类目」，点了打开确认，删除后它的要素都变成未分类。
- 名字、别名被占的提醒现在从外壳的模态层出来（测试读要素对话框问的是什么）。

故事线页（`tests/storyline.rs`，3 个）见 [m13-storyline.md](m13-storyline.md)。

要素面板（`tests/panel.rs`，5 个）：

- 类目按拼音是「地点、人物、物件与往事」；每个要素列一次；类目里按拼音；按创建时间时类目和要素都是 id 倒序。
- 默认紧凑索引，切到名称列表；全部折上、全部展开、单个折上；两种视图都画得出来。
- 「新建要素」建在这个类目里并打开；「新建分组…」建「老街」和第一个要素，重名的不建；分组排在不在分组里的要素前面；改名「旧街」改了组里每个要素。
- 「新类目」建出「New Category」，空着也列出来；没有类目的要素列在最后的「未分类」里。
- 外壳的左栏切到「要素」：画的就是这个面板，读出了全部类目；每一半只做一个。

外壳的孤儿文案检查也扫了新 crate，用到的键都在。

## 待协调

1. **F3（dr-workspace）**：补丁（`patch.*`）、类目的两种模版（`category_template.*`，含正文模版 `body` / `set_body`）、引用（`mention.list`）的命令都有了，这几块是下一个里程碑的活（见「还没做的」）。
2. **F6（dr-shell）**：⋯ 菜单让模块加行、左栏让模块画面板，两个挂接点都有了、都接上了（第三轮）。
3. **F3（dr-workspace）**：要素的「最近修改」（名称列表的日期）现在取正文最新一次存盘的时间；旧版改字段、改名也算修改。要的话 `ElementInfo` 带上 `updated_at`。
4. ~~**F5 / F7**：取色器~~：**已做**，F5 第六轮的 `ColorSwatch`（系统取色器），第四轮换上了。

## 还没做的

这一节是第二个里程碑时写的，下面几样后来在别处做了（2026-12-17 对过代码）：补丁是 `dr-view-elements/src/patches.rs`；类目的两种模版在格式 5 里成了条目模板（`dr-view-templates`）；关联在格式 5 里成了关系（`dr-view-relations`，[kernel-v5.md](../kernel-v5.md) 第 19 节）；左栏的悬停卡和 A / M 记号见下文「K4 G2」以后各节。剩下没做的：

- 设定图。
- 名称列表里吸顶的类目头。
- 帮手改概述、改字段时的演示（阶段 5）。
- 目录栏里「概述 / 传 / 字段 / 关联 / 补丁」几项。

## K4 G2：v3 显示器（第一批）

分支 `codex/k4-g2-levels`，从已含 K4-0 两次交回的 main `27806732` 开始。
本批只接 v3；上文 v2.2 的面板、分类和对话框继续走原来的入口。

- `panel::v3` 向 K4-0 登记 `list`、`grid`、`island`；`dr-view-ideas`
  登记 `board`。左栏与层级页使用同一个显示实体，快照刷新保留折叠、看法和滚动。
- 列表沿有效住处树的文稿顺序展开。成书层级有文稿顺序／按故事线两种看法；
  后者按有效主归属泳道分组，没有泳道归属的叶子列在未归属，条目不重复。
- 网格使用紧凑条目格；岛屿按子层级画砂笔框和紧凑索引。列表、网格与岛屿
  以 GPUI ListState 只构建可见项；折叠改变可见行，条目导航与共同悬停卡复用外壳。
- 列表、网格、岛屿的住处条目和该层接收的归属条目分节。显示不改归属和住处，
  不把归属展开成住处子树；看板的层级页分节随第二批交回。
- 看板按 `layout.board` 排卡片；没有坐标时用固定间距，负坐标用画布原点平移显示。2026-12-04 作者定：下面什么都没有的层级不单占一列，是上一层那一列里的一张卡（见 [K4](k4-panel-fill.md)）。2026-12-05 作者定（左栏原型第 6、7、8 问甲）：看板改成一个层级一段、从上往下，段里的卡铺满宽度，不再读写 `layout.board`，拖卡片改树里的先后（见 [K4](k4-panel-fill.md)）。
  本批读取坐标；拖放写入随第三批交回。
- 新标签在 `dr-i18n/own` 九种语言中提供；`locales` 由脚本生成，没有改旧版源文案。

永久契约 `dr-view-elements/tests/v3_levels.rs` 覆盖文稿顺序／折叠、住处与归属分列、
有效主归属分组、未归属、网格与岛屿条目一致、坐标与其他 layout 字段保留和 v2.2 隔离。
真窗口场景为 `dr-cli/scenarios/k4-g2-displays.json`，使用 `seed:v3-lite`；
包含四个显示模式、左栏／层级页注册、看板相对坐标和旧版左栏。

### K4 G2 交回

第一批交回显示器；层级页设置、大纲与拖动、悬停卡选择器仍在后两批。
交回分支 `handback/k4-g2`，开发分支 `codex/k4-g2-levels`；已同步 main `91a74675`
（K5 叶子模板编辑器）。没有合回 main，没有推送。

本批提交：`ad2475e5`、`ecb9be16`、`4c0f7a7c`、`fee7433f`、`5e4a552f`、
`bbcd148f`、`e300b31c`、`866a8e94`、`04184b56`、`2d75cc1c`、`81e5a194`，
以及同步 main 的 `3bcfd6a7`、`22f767ca` 和本节验收记录提交。

`CARGO_BUILD_JOBS=3`，全套 fmt、Clippy（all-targets／`-D warnings`）、test
（**2051 通过／0 失败／22 忽略**，单线程）、xtask（含审计）和根目录
`pnpm public:check` 全过。日志在忽略目录 `next/target/acceptance/k4-g2-checks-1-receipt/`。
随后显式重建 `drifting/debug-bridge`，复制到隔离验收目录再跑，避免普通测试构建覆盖
待验收程序。真窗口 `k4-g2-displays.json` **52/52 步、0 pending**；
`check-v3-displays.py` 从实际 AX 坐标核对看板相对位移 **40 × 80 px**。
五张截图全部目检，结果在 `next/target/acceptance/k4-g2-displays-receipt-1/`。
素材与数据库由 v3-lite 合成种子生成；没有使用日用库。九语 own 和生成文件同步通过。
本批不声称 heavy 性能通过：左栏打开／滚动对照测量在最终批统一交。

### K4 G2 待协调

1. **F6／K4-0：层级设置区注册口（已接实现）。** 原 `v3/page.rs` 的设置区写死为
   「Settings + 有效显示方式」，`v3::Registry` 没有该区的 maker。请增加
   `add_level_settings(cx, maker: Fn(LevelHost, &mut Window, &mut App) -> Rendered)`，
   与现有显示器一样保留实例、调用 `on_refresh`，在层级页的第三块挂接。
   有效值与来源直接消费 `book.v3().levels`，不需要另造查询。设置不属于模板内容模块，
   不增加持久化模块种类。G2 在 `category.rs` 提供该 maker。
   用 `add_page_view` 替换整页会绕过外壳的 v3 composition 状态和换模板后的层级／叶子
   切换，因此不采用整页替换。F6 的 `a9115af6` 已提供注册口，G2 合入该接口提交，
   只在自己的 `category.rs` 和 `lib.rs` 登记 maker，没有代改公共组合页面。
2. **G1：登记实际正文编辑器供大纲使用。** G2 在拥有的 `workspace/outline.rs`
   提供 `dr_shell::Workspace::register_v3_outline_editor(&PageHost, Option<(&str, &str)>, &mut App)`。
   请在 `dr-view-page` 每个正文编辑器准备完成、`PageHost` 已构造而尚未移进 Chrome 时，
   调用 `Workspace::register_v3_outline_editor(&page, Some((&host.entry, &host.module.id)), cx)`；
   全书的 `PageHost` 调用第二参数 `None`。替换编辑器时重新登记。不在 G1 按 show_outline
   过滤，G2 逐快照核对活动模板配置。注册只保存弱编辑器和弱 workspace，不重借外壳；
   选择当前聚焦／导航指定／首个可展示的正文，读取实际高度、滚动和光标，不伪造段落几何。
   接口 `09142d08` 按作者要求先单独交回，G1 `3278b584` 在第 58 批接线。
   第一次联合窗口发现全书重排后 Book 标签被清掉；F6 `d2c0c918` 在第 60 批
   main `236196de` 修复导航存在性后，本组完成 **171/171、0 pending** 的联合冒烟，
   全书重排后的重新登记、show_outline 刷新、实际输入／撤销均通过。
   同一条目可在多个模块标签分别实例化正文；注册表保留各实例，并按当前页面的焦点
   层级筛选，避免最后登记的隐藏标签接走光标。永久 GPUI 回归修复前选错实体、修复后通过；
   注册接口与 G1 调用不变。本协调项关闭，原失败诊断保留在忽略的 acceptance 目录。
3. **F6／K1 查询：历史 heavy 加载记录（性能暂缓，不阻挡交回）。** 标准 debug 的 v3-heavy 在 120 秒后
   `book.loaded=false`，G2 显示器尚未实例化。一秒采样看到
   `book::v3::load → EntryList → effective_parent → entries_map → resolve_autolink_name_conflicts`
   的读取链，属于 G3／K5 已记录的快照加载协调项。下面同配置开发优化对照仍需约 26 秒
   才看到左栏首条目；不把滚动绘制样本当成加载性能已经过关。原始状态、采样和日志在
   `next/target/acceptance/k4-g2-heavy-standard-diagnostic/`。本组不跨界改查询或快照实现。
4. **G4／K2：右栏统计与审阅宿主（2026-11-10 已分派给 G2）。** 作者选择保持
   各组边界，由整合者安排外壳和公共命令接线；G2 只接所拥有的
   `dr-shell/src/workspace/sidebar.rs::right_body`，不改 G4 视图、K2 命令、
   F6 的 `toggle_search` 或 `progress.md`。两支须在旧 `book::nav_target` 转换前
   按书版本分流，保留 `Entry { id, module }`、Material、Book 的真实范围；
   跳转直接映射外壳 Target，不能把非正文模块或模板页当作全书。
   G4 的统计与审阅均提供版本化 `v3_panel::panel`；统计用 `v3::Scope`，
   审阅用 `Option<v3::Target>`（None 为全书，Entry 保留 module）。
   第 60 批 main `236196de` 已正式接统计接口 `7e2cd7d0`，G2 已消费并接入真实范围；
   条目模块不做旧目标转换，模板页留空；回调核对书与库实例后直接打开 Target。
   两项宿主永久测试通过，含实际面板范围、非正文范围和换书／换库后的旧回调拒绝。
   第 61 批 `f3709422` 已正式接审阅接口，本组以 `32da898d` 同步 main 后接入只读宿主，
   不消费 G4 此后尚未正式交回的写入适配。模板页留空，非正文模块保留精确范围；
   实际 ReviewView 的 Current 过滤与跳转、换书／同 ID 换库后的旧回调拒绝已有永久测试。
   第 65 批 main `282587bb` 正式接收 G4 写入适配后，本组以 `bc8279d1` 同步；
   审阅面板签名不变，G2 仍只传精确目标、记号与受保护的导航回调，写入实现由 G4 提供。
   本组四项范围／回调／拖动宿主回归在新 main 组合上通过，不以此冒充 G4 写入窗口验收。
   新窗口场景 `k4-g2-review-drag.json` 核对实际范围入口，结果另记；不能把 GPUI 跳转
   测试写成已经点击了窗口中尚无 AX 名称的箭头。
   依原协议跑全套检查和窗口验收后才前移 `handback/k4-g2`；不把此前左栏的
   2066 项检查或 160 步窗口结果作为右栏已经验收的证据。大纲联合结果见上文第 2 条。
5. **G3：公共树拖动来源（新增实现，待正式交回合 main 后消费）。**
   `dr_shell::v3::EntryDrag::new(PageViewHost, entry, title)` 是中立的实际 GPUI 拖动载荷，
   左栏／层级显示器已使用它；公共字段为 `book`、`entry`、`title`、`span: Option<f64>`。
   `page()` 取得来源快照与库；`set_grab(x)`／`grab()` 共享最初按下位置距来源左边的横距，
   非有限值不覆盖已有距离。`matches(&PageViewHost)` 比较 workspace、书、库实例和所见
   版本，不在渲染期间借活的外壳；`is_current(&App)` 只在输入回调中重验当前宿主。
   接收端仍必须通过版本守卫提交，不能把 UI 核对当成写入授权。
   `with_source<T: Any>`／`source<T>()` 为渲染器的私有手势上下文；G2 用它保留稳定实体中的
   实际按下点和看板原位置，G3 不必知道此类型。克隆共享抓距与上下文，保留库 lease；
   无效条目、跨书、同书 ID 换库、换 workspace 和旧版本拒绝已有永久 GPUI 回归。
   G3 在自己的接收端消费公共类型；本组不改 `dr-view-timeline`，也不让 shell 反向依赖它。

## K4 G2：层级页（第二批）

G2 侧由 `category::v3::make` 提供八项层级设置：有效值、来源、该项覆盖的还原。
选择器只改变所选设置，显式清空默认模板／住处与恢复继承分别保存；泳道的接收开关
遵循内核的强制值。书快照刷新不替换对话框实例。每次写入携带所点击快照的书版本，
书或库已经更换时不准入；准入后的数据库任务持有自己的库句柄，关闭视图不取消写入。
看板层级页另分住处、归属两个画布，左栏继续是紧凑的合并导航画布，显示不改变住处。

新增四项合成契约验证清空／还原／来源、其他覆盖与 layout 保留、过期或非法写入
不覆盖新值、换书／换库时阻止旧选择器写入、看板页分节；`v3_levels` 合计 8 项通过。
真窗口场景为 `dr-cli/scenarios/k4-g2-levels.json`，逐项操作八项设置；关闭接收再打开
会恢复显示保留的归属，不把读取时隐藏的关系删除。`check-v3-levels.py` 检查归属标题
和成员确实位于画布视口内，并且内部滚动前后外层页面没有移动。检查完成前不前移
第一批交回指针。新标签仍全部来自九语 own。

### 第二批交回

开发分支 `codex/k4-g2-levels`，交回分支 `handback/k4-g2`。新增实现提交
`abaec457`、`0a1aeff8`；`b45db5d8` 合入 F6 的设置区接口 `a9115af6`，
`39c14f1c` 同步 main `c6a21f11`（G3 的摆放、时间钉与泳道颜色）。共享 `lib.rs`
只合并三条各自的登记调用，九语文件自动合并后通过生成同步检查；没有改其他组的实现。

`CARGO_BUILD_JOBS=3`。全套 fmt、Clippy（all-targets／`-D warnings`）、test
（**2061 通过／0 失败／22 忽略**，单线程）、xtask（含审计）、`pnpm public:check`
全过，日志 `next/target/acceptance/k4-g2-checks-2/`。检查后显式重建调试桥并保护
验收程序，再跑显示器 **52/52**、层级页 **103/103** 步，均 **0 pending**；
两项结果校验脚本都通过，九张截图逐张目检，目录 `next/target/acceptance/k4-g2-native-2/`。
八项设置的修改均从 F3 读回；恢复继承、接收关闭／恢复、成员住处不变和内部滚动
都包含在场景中。本轮为英文浅色真窗口，不代表九语言全部布局或完整读屏验收。
本会话未合回 main、未推送；大纲、拖动、悬停卡三种选择器与 heavy 测量留最终批。

## K4 G2：大纲适配接口（单独交回）

作者要求把 `09142d08` 的接口提前交回，供 G1 在 main 上接线。`5f9f69d5` 已同步
main `ef6c1ffa`（第一批显示器的整合），只处理 `lib.rs` 的登记顺序冲突；第三批未完成
的选择器改动单独保存，未混入本次指针。

注册口及调用方式见「K4 G2 待协调」第 2 条。适配器只保存弱编辑器引用和库实例标识，
大纲读取真实正文的高度／滚动／光标；v3 逐模块遵循 show_outline（2026-11-16 内核 v5 OL 起不再看它，每篇正文都列）。旧版大纲继续走原入口。
此处交付的是编译可用的注册口与接收端，G1 的登记调用尚未接入，联合真窗口留后续，
不将前两批的窗口场景当成 v3 大纲已验收。

`CARGO_BUILD_JOBS=3`，fmt、Clippy（all-targets／`-D warnings`）、全量 test
（**2061 通过／0 失败／22 忽略**，单线程）、xtask（含审计）、根目录 public 全过。
最终日志 `next/target/acceptance/k4-g2-checks-outline-api-final/`；较早一次因登记冲突
尚未解决而退出的 fmt 不算通过记录。交回仍用 `handback/k4-g2`，开发分支
`codex/k4-g2-levels`；本批新增 `09142d08`、同步提交 `5f9f69d5` 及本记录提交。
没有合回 main，没有推送。

## K4 G2：拖动与公共选择器（第三批实现中）

`menu::v3` 登记公共条目卡的新建、换模板、归属到；操作前重新核对书、库实例和目标。
`data::v3` 从作者看到的快照准备写入，统一携带书版本守卫。换模板只列满足住处、
子条目、当前有效归属和泳道约束的模板，保留原模块数据；不重写读取时隐藏的原始关系。
归属选择器可添加／移除归属、设置／清空显式主归属，不改变住处。

新建使用当前层级（叶子则取其有效住处）的默认模板与住处规则；不擅自用第一项模板
代替缺失的默认值。对话框固定打开时的设置，作者输入的标题不随快照刷新丢失。
期间设置改变会拒绝旧提交；显式重试后重新显示住处和模板选择，保留标题。
成功后等外壳快照含有新条目再导航，避免用尚未刷新的快照丢掉待打开的页面。
准入后的数据库任务独立持有库句柄，关闭接收视图不取消已经准入的写入。

列表、网格、岛屿和看板中的条目可拖动：普通层级接收住处，接收型层级接收归属，
叶子前后用于同层排序。允许模板和循环限制交给 v3 模型复核；同层排序按原始兄弟序列
计数，包含逻辑删除的槽位。看板中的拖动只改 `layout.board`，保留 grid 与 relation_graph（2026-12-05 作者定：看板上拖动改树里的先后、搬家或挂上去，不再写 `layout.board`，见 [K4](k4-panel-fill.md)）。
归属节不显示会展开住处子树的折叠按钮；每个显示位置有独立的拖动几何和状态。

永久契约 `dr-view-elements/tests/v3_actions.rs` 共五项，覆盖默认值／住处与原子归属、
换模板后的关系和内容保留、非法循环与允许模板、包含删除槽位的排序、看板布局及过期写入。
`v3_levels` 另补换书期间旧快照的保护；本轮两组共 **13 项通过**。
最终窗口场景 `dr-cli/scenarios/k4-g2-actions.json` 在调试桥上逐项执行手势与公共卡操作，
本轮 **160/160 步、0 pending**，五张截图逐张目检；看板读回写入坐标，并由
`check-v3-displays.py` 核对实际 AX 相对位移 **40 × 80 px**。结果在忽略目录
`next/target/acceptance/k4-g2-actions-19/`。早期的角色定位、动态等待键和悬停卡遮挡等
脚本失败记录也保留；它们不计为通过。本轮尚未跑最终全套检查或大纲联合验收，
此处不宣称第三批已经交回。

左栏性能探针在 `dr-view-ideas/scripts/window-sidebar-bench.py`，使用独立的 heavy 与
v3-heavy 合成库。`dr-view-elements/measure-v3` 仅在显式 feature、debug_assertions
和输出环境变量均开启时收集 GPUI CPU draw／layout／prepaint／paint；默认和发布脚本
不启用。桥往返与窗口 CPU 绘制分别计时，不把桥往返称为绘制帧，也不声称 GPU 或实际呈现。
生成器 `dr-view-ideas/examples/sidebar-evidence.rs` 只接受完整的两档测量，生成 F8 格式的
里程碑证据；原始窗口结果、截图和数据库保持在忽略目录。

### 左栏 heavy 对照

证据由生成器写入 [k4-g2-sidebar-window-bench.json](../acceptance/k4-g2-sidebar-window-bench.json)，
输入是原始调试桥测量，不手改 JSON。heavy 与 v3-heavy 使用同一种子及相同正文指纹，
各自一个新的隔离档案、一个新 App 进程，窗口 1440 × 900；两档都向下 60 次、向上
60 次，每次 56 px，并验证首条目离开后回到左栏。四张滚动截图已逐张目检。

两档均为开发构建：`dr-workspace`、`dr-doc`、`dr-model`、`dr-store` 临时
`opt-level=2`，其余保持 `opt-level=0`，显式开启 `drifting/debug-bridge` 和
`dr-view-elements/measure-v3`；编译并发为 3，没有改项目默认配置或发布脚本。
打开计时从 `book.open` 到实际左栏首条目，含 CLI／IPC；系统磁盘缓存没有清空。
滚动时关闭底栏，记录期间整窗 GPUI CPU draw；不含 GPU／实际呈现，不套发布档帧预算。
两代主页内容与默认看法不同（旧版按故事线，v3 按书稿顺序），因此这里是该窗口场景的
对照，不把差值全归于左栏实现。每档只测一次打开，不作分位数推断。

| 档位 | 初次打开至左栏首条目 | CPU draw 样本 | CPU draw 中位数／p95 | 滚动桥往返中位数／p95 |
| --- | --- | --- | --- | --- |
| heavy（v2.2） | 143.64 ms | 571 | 2.699／3.224 ms | 9.755／53.032 ms |
| v3-heavy | 26202.58 ms | 545 | 1.225／1.975 ms | 6.548／10.657 ms |

完整来源指纹、种子规模、机器与负载、每个原始样本均在生成证据中。原始报告和截图位于
`next/target/acceptance/k4-g2-sidebar-heavy-final/`。此前因时间线也有同名卡片而错误要求
全窗唯一条目的测量已标失败并保留在 `k4-g2-sidebar-heavy/`，不计入上表。
标准 debug 的 120 秒加载超时另见待协调 3；本次开发优化对照不关闭该项。

### 第三批准备状态（G1 联合验收前的历史检查）

开发分支仍为 `codex/k4-g2-levels`，实现提交 `38962ccc`；测量、指纹生成器和本节
另存为本次记录提交。独立验收使用 `CARGO_BUILD_JOBS=3`、测试单线程，fmt、
Clippy（workspace／all-targets／`-D warnings`）、全量测试
（**2066 通过／0 失败／22 忽略**）、xtask（含审计）、根目录 public 全过。
日志在 `next/target/acceptance/k4-g2-checks-3-independent/`。
测量生成器的来源指纹随后扩至参与整窗场景的外壳、主页、CLI／桥和数据层，
目标 Clippy、重生成、fmt、九语同步及 xtask／public 复核也通过；没有改测量样本。
当时新增的 measured evidence 为 fresh，已有其他里程碑的 stale 记录按 F8 原样保留。

操作窗口 **160/160**、0 pending 和 heavy 对照见上文；大纲仍只交了接口，
没有用占位正文冒充联合验收。复查 main 的第五十五批记录，G1 接线尚未被接收；
按作者约定，收到 G1 正式交回后再合入 main，验证实际正文及全书编辑器的大纲。
因此 `handback/k4-g2` 此时仍指向已单独交回的 `d2ddab9f`，本次不前移。
本会话没有合回 main、没有推送。

### 第三批交回及第 63 批退回（2026-11-10）

开发分支 `codex/k4-g2-levels`，交回指针 `handback/k4-g2`。本批含树上换住处／排序、
看板坐标、公共卡新建／换模板／归属，及 v3 统计范围宿主；实现为 `38962ccc`、
`074abef0`、`c9bba43e`、`e3f818ed`。大纲保留同一模块在多个标签中的实例，按当前页面
焦点层级取实际编辑器，修复隐藏标签接走光标；G1 注册接口不变。以 `7d687b69` 同步
第 60 批及其主线记录 `014cea40`。没有删除 v2.2 测试，没有新增公共命令或改公共签名。

`CARGO_BUILD_JOBS=3`、测试单线程：fmt、workspace/all-targets Clippy（`-D warnings`）、
workspace test **2145 通过／0 失败／22 忽略**、xtask（含审计）、public 全过，日志为
`next/target/acceptance/k4-g2-checks-3-joint/`。隐藏归属／并发重试、实际统计面板范围／
旧回调隔离和大纲多实例归属均有永久保护，后者修复前红、修复后绿。本轮冒烟源为
`k4-g2-outline.json`，169 项功能步骤加 2 项副屏前置核对，**171/171、0 pending**，
在 `next/target/acceptance/k4-g2-stats-outline-secondary-4/`。全书重排后的重新登记、
show_outline 刷新、实际输入读回／撤销及模块标签关开均通过；统计窗口核对范围入口，
数值和模块回调由实际面板永久测试核对。前三轮的定位、关闭动作及隐藏编辑器误选
失败记录保留；最后一项已修复并永久回归，不靠重试放行。

待协调：按整合会话第 61 批通知，审阅宿主及中立的公共树拖动来源在下一批继续，
不打断本批全套检查。性能／heavy／截图目检和样式依最新规则暂缓，旧测量只是历史记录，
本轮不计为通过。未合回 main，未推送。

交回指针 `c54fda05` 在第 63 批被退回，尚未接收：取消可见归属 A 时，
K2 的 `membership.remove` 会清掉已回收泳道 B 下保留的时间线摆放，恢复 B 后原位置
41、长度 7 已丢失。整合探针及日志在公共 Git 目录
`integration-evidence/batch-63/hidden-membership/`；G2 在 `v3_actions.rs` 补消费者永久回归，
通过 `prepare(...).commit(...)` 使用实际书快照守卫，同时检查隐藏原始摆放与恢复结果。
现有命令修复仍归 K2；不绕过守卫、不丢失败草稿、不把本组此前 2145 项通过结果当成
第 63 批已经过关。合入正式修复、接完审阅宿主和公共拖动来源后，全套检查及副屏主流程重交。

返修续接只读审阅与公共拖动来源，细节见待协调 4／5；两项新增永久 GPUI 回归连同
统计／范围映射共 **4/4 通过**，目标 all-targets Clippy、fmt、九语同步检查通过。
`k4-g2-review-drag.json` 在副屏真窗口 **194/194、0 pending**，原始记录在
`next/target/acceptance/k4-g2-review-drag-secondary-2/`；窗口激活、可见，1440 × 900
完整位于内置副屏。真实树上移动／排序／归属、显式失败重试与看板位移通过；审阅窗口
核对 Current 过滤、条目／模块／非正文／模板／素材／全书入口，精确跳转由实际面板
永久测试覆盖。首轮查找评论误用 AX Label 而失败；51 步短诊断确认实际角色为 StaticText、
目标和 Current 正确，修正选择器后整场通过。失败与诊断原件均保留，产品代码未靠复跑放行。
该续接阶段尚未消费 K2 修复，也未重新跑全套或前移交回指针；后续组合验收见下节。

### 正式 K2 组合验收中断（2026-11-10）

按整合者同批验收的新安排，开发分支 `codex/k4-g2-levels` 以 `54b3af9e` 同步
main `07fd3c15`，再以 `cd3a526a` 合入正式 K2
`763ce98b3e5295fc0bd30c69646e9c0aa931b545`；只消费这一份正式交回，不含后续链接／M14
WIP。G2 新增 `53f205fa` 的真实 Mutation 消费者回归和 `34e2552a` 的审阅／公共拖动来源，
其余第三批功能沿用前述提交。受检源码冻结在 `cd3a526a2b3f4d888ef9b930c97fdb67583d354e`。

`v3_actions` **7/7 通过**，隐藏泳道 B 下 at=41／span=7 的原始摆放与恢复回归已由红转绿。
`CARGO_BUILD_JOBS=3`、测试单线程的全套在 fmt、workspace/all-targets Clippy 通过后，
因 `dr-export/tests/book_file_v3.rs:356` 的
`v3_import_rolls_back_prose_if_the_book_genesis_is_damaged` 中断：**490 通过／1 失败／3 忽略**。
损坏导入返回 Err 后仍多留一个新 book 文档，原有 20 个文档仍在。全套日志在
`next/target/acceptance/k4-g2-checks-4-k2-g2-combined/`；未继续到该轮 xtask／public 或窗口验收，
不以 K2 源分支或此前 G2 的通过记录代替组合通过。

同一原二进制 `next/target/debug/deps/book_file_v3-21ca1dc05c282a83` 的单项 3 次通过，
整文件有界诊断前 9 次通过、第 10 次同断言失败后停止；失败原件为
`next/target/acceptance/k4-g2-genesis-file-original-10.log`，整合者另存公共 Git 目录
`integration-evidence/batch-66/import-rollback/` 并交 G4 修复。没有改 dr-export／dr-store、
删断言或以重跑通过放行。待正式修复配对后重验组合；副屏新窗口按整合者通知暂缓启动，
原失败与已完成窗口证据保留。`handback/k4-g2` 仍为 `c54fda05`，未合回 main，未推送。

随后以 `bc8279d109827c6839dfe58edacffc9acc9b50da` 同步正式 main `282587bb`。
三处追加冲突均保留双方：公共 `drag`／`history` 模块、两份命令覆盖测试来源、K2 scoped
restore 与 K6 新增命令的排除规则；没有手改生成快照。格式与九语生成检查通过，
实际宿主回归 **4/4**、目录契约 **11/11**、命令注册覆盖 **1/1** 通过，日志分别为
`next/target/acceptance/k4-g2-main65-host-tests.log`、`k4-g2-main65-catalog-tests.log`、
`k4-g2-main65-command-coverage.log`。原整批回滚失败仍待 G4 正式修复配对；副屏时段已释放，
本组合尚未新开验收窗口，也未据这些局部通过前移交回指针。

### 第三批正式重交（2026-11-10）

开发分支 `codex/k4-g2-levels`，提交本节后前移 `handback/k4-g2`。相对 `c54fda05` 的
本轮顺序为 `32da898d`、`53f205fa`、`34e2552a`、`fdf086e6`、`54b3af9e`、`cd3a526a`、
`bc2904aa`、`bc8279d1`、`068eb171`、`1e5e8b15`，加本节记录；其中 `53f205fa` 为真实
Mutation 隐藏摆放回归，`34e2552a` 为审阅精确范围宿主和公共 `dr_shell::v3::EntryDrag`。
受检源码冻结为 `1e5e8b152ce2579df0a233d1f1effee94b058e33`，包含正式 main `0f562934`、
K2 `763ce98b` 和 G4 `39416a46`，不含这些分支此后的 WIP。三处追加冲突按前节保留双方；
G2 没有代修已有内核／归档方法，没有新增或删除 v2.2 测试，新增公共载荷 API 见待协调 5。

`CARGO_BUILD_JOBS=3`、`RUST_TEST_THREADS=1`、`DR_UI_REQUIRE_FONTS=1`：fmt、
workspace/all-targets Clippy（locked／`-D warnings`）、workspace test
**2260 通过／0 失败／22 忽略**、xtask（含审计）、public 全过；导入／回滚六项及 G2 操作七项
都在全套通过。原件在 `next/target/acceptance/k4-g2-checks-5-final-g4-rollback/`。
标准 debug／`seed:v3-lite` 的 `k4-g2-review-drag.json` 首轮 **194/194、0 pending**
（192 项功能步骤加 2 项副屏前置），在 `next/target/acceptance/k4-g2-final-combined-secondary-1/`。
窗口 1440 × 900 完整位于内置副屏，四处检查点及连续 144 份 app.info 均 active／visible；
树、看板、守卫选择器和审阅范围通过，精确模块跳转／旧回调隔离由全套实际面板回归覆盖。
验收 App 已退出并释放本人租约，源码之后只补交回文档。

待整合：根已用原隐藏摆放与两项真实 undo 接管探针验证正式 K2 组合；第 63 批的最终接收
仍由整合者判定。整合者另报告：main65＋G4 `39416a46` 的单个跨功能永久契约中，带完整
快照的格式 3 书导入新书后 `entry_snapshot.list` 为 0（应为 1），G4 正修归档映射；按同批
安排，本组完成固定组合后照常重交，最终根批次另配 G4 最新正式修复再检查，不取其 WIP。
G3 待公共载荷进 main 后消费接收端；性能／heavy／截图目检和样式按既定阶段处理，不计本轮
通过。此前 490／1／3、第十轮回滚失败、AX 角色诊断及早期大纲失败原件全部保留；旧绿测不替代
本轮结果。G2 本轮没有新增产品文案，原文案均在 own 九语及生成检查内。未合回 main，未推送。

## 内核 v4 · T1 层级设置与开关入口（2026-11-13）

按 `kernel-v4.md` 第 2、3、14 节更新 `dr-view-elements` 与 `dr-view-element-overview`：

- **设置面板按条目「层级」开关挂载**：外壳只在 `entry.level == true`（`book.v3().levels` 存在该条目）时挂载 `category::v3` 的设置面板；开关关着时不渲染「下面」的设置，保留的覆盖值留在数据层不动。
- **移除 `allow`，露出 `lane`（泳道）**：清理原残留在值转换路径中的 `allow` 分支，`prepare_override` 拒绝 `allow`；在设置面板与覆盖选择器中新增布尔项 `lane`（「泳道」，九语 `v3Levels.lane`），支持开启、关闭与还原继承来源，使任意开着「层级」开关的条目都可按设置成为或退出时间线泳道。泳道开启时「接收归属」照内核规则显示强制开启。
- **公共条目卡开关入口**：`menu::v3::register` 通过 `add_entry_card_rows` 为所有条目登记 `entry-toggle-level`（「层级」，勾选态反映 `entry.level`），点击复用外壳 `dr_shell::v3::page::toggle_level` 的同一套前置守卫、子条目确认与一步撤销流程。（2026-12-13 作者定：该开关已从公共条目悬停卡移除，层级切换收敛回条目页「下面」与结构设置；见 `tests/v3_levels.rs::entry_card_omits_level_switch_row_for_every_entry` 与 `tests/v5_kb_keyboard.rs`。）
- **全景泳道判定**：`dr-view-element-overview` 与 `dr-view-elements` 的列表分组、泳道筛选统一通过 `BookV3::is_lane` 判断（仅认开关开着且有效 `lane == true` 的条目）。

新增永久回归见 `dr-view-elements/tests/v3_levels.rs`（`lane` 覆盖切换与还原、`allow` 拒绝、条目卡 `entry-toggle-level` 状态）。

## 内核 v4 收尾（2026-11-13）

- 书稿列表「按故事线」分组收的是成书序列里有编号的条目（`BookV3::manuscript_number`），按编号排，不管「层级」开关：开着开关的章照旧在它的故事线下面；没有成书正文的中间层（比如「第一卷」）不列。永久测试 `tests/v3_levels.rs` 的 `grouped_list_keeps_numbered_entries_whose_switch_is_on_under_their_lane`。
- 「下面」的设置面板里，「成书」只在这个条目是最外层的成书层级时显示开启（`BookV3::is_manuscript_root`）；从上面继承来的成书设置不算，来源显示为默认。
- 书架上「要素」的计数按模板认装内容的条目（`linkable`，没有模板的也算），不按开关（`dr-workspace/src/commands/book.rs`，测试 `tests/shelf.rs`）。

## 内核 v5 · P1 文件夹里拖着调先后（2026-11-13）

按 `kernel-v5.md` 第 4 节与 `v5-tracks.md`「P1」更新 `dr-view-elements`、`dr-shell` 与 `dr-i18n`，不改动书格式或数据层：

- **同文件夹拖放调先后（三处共用 `LevelDisplay`）**：左栏列表（`DisplaySurface::Sidebar`）、条目页「下面的条目」与层级页（`DisplaySurface::Page`，列表与网格两种看法）统一支持同文件夹内拖动排序。列表叶子行按上下半区取 `Before` / `After`（落点用上／下发丝线提示，不用左嵌竖条）；网格瓷砖按左右半区取 `Before` / `After`；子文件夹行顶／底各 25% 为 `Before` / `After`，中间 50% 仍为拖进该文件夹（`Into`）。提交走既有 `entry.move`（`{book, id, parent, index}`，按含逻辑回收槽位的原始兄弟序列换算 `index`），附带 `RecordKey::children_of(parent)` 与锚点条目的显式前置守卫；原位未变的拖放不落空提交、不污染撤销栈。看板与岛屿保持自由摆放，不参与重排。
- **本机查看顺序**：列表与网格（非按故事线分组时）提供「手动 / 修改时间 / 创建时间 / 名字」四档切换（九语 `v3Levels.sort{Manual,Updated,Created,Name}`）。选择仅存于本机 `local_state`（`memory:<book>:v3.level.sort.<level>`），不进书文档、不改 `BookV3.revision`，跨表面同步且重开保留。「修改时间」汇总条目时间戳、正文文档头与有效编辑日志（纯移动 `EffectAction::Moved` 不算修改）；「名字」采用 ICU 中文拼音加数值自然序。切到非「手动」看法时禁用同文件夹重排以保护手动顺序，跨文件夹搬家与接收归属照常可用。
- **一步撤销与成书顺序**：成书层级的章节与子文件夹重排后，`BookV3.manuscript` 与章序号立即按新的手动顺序重算；起拖或落点时焦点交接至 `LevelDisplay`，按 `⌘Z` / `Ctrl+Z` 走外壳对象级撤销一步还原（正文编辑器聚焦时先撤刚在正文旁边做的那几步，再撤正文输入；规则见 `f6-shell.md`「光标在正文里、按了正文旁边的按钮」）。结构视图的根文件夹顺序归暂缓的 `T9 结构视图`（见 `v5-tracks.md`）。

新增永久回归见 `dr-view-elements/tests/v5_p1_reorder.rs` 与 `dr-shell/tests/v5_p1_undo.rs`。

留到打磨阶段的一处（2026-11-15 合并时记）：按「修改时间」看的时候，每次书有变动都在主线程把全部正文文档的时间和撤销记录重读一遍（`data::v3::updated_timestamps`），重型书上可能卡。它不是默认的看法，先不拦；打磨时挪到后台或缓存。

## 内核 v5 · T1 层级的列表与拖动（2026-11-15）

**大白话。** 放章的那个列表不再能在「全书顺序 / 按故事线」之间切，也没有「未归属」那一组了：左栏的 Tab 和条目页上都只有这棵树。树里开着「收别处的条目」的条目展开后先是住着的，再是挂着的；所以故事线的 Tab 里每条故事线展开就是挂在它上面的章，挂在两条线上的章两条下面都有。照 `kernel-v5.md` 第 16 节「层级的列表」和作者 2026-11-15 的「去掉，只留树」。

- **一棵树**（`panel.rs` 的 `rows_sorted`，参数从 `grouped` 换成 `DisplaySurface`）：`Page` 是条目页的「下面的条目」（只列住着的）；`Members` 是「挂在这里的条目」（只列挂着的，每行右边灰字「住在「构想」」）；`Sidebar` 是 Tab 里的树（第一行是这个层级自己，在视图里时上面一个带视图图标的小标，然后住着的、再挂着的）。树里挂着的条目在它挂的每一处都出现，也在它住的地方出现；只有「挂到自己下面」这种环会被截掉。`Row::Section` 和 `Section` 去掉了，`Row::Member` 带上 `depth`；`board_sections` 换成 `board_ids`。`ROOT_LEVEL`（空字符串）是最外层，给挂在根上的 Tab 用。
- **拖到条目上是住还是挂**（`data.rs` 的 `drop_attaches`、`resolve_drop_with`、`drop_target_with`、`prepare_drop_with`）：只开着层级的搬进去住，按着 ⌥ 也是搬家；两样都开着的（写书模板里的「分类」）搬进去住，按住 ⌥ 拖是挂上去；只收别处条目、不开层级的（故事线）放不下，不接（2026-11-16 T9 改，任务书 T9 第 1 条：左栏里拖只有一个意思，搬家；挂在底栏的泳道上或条目页「挂在这里的条目」里做。原来这里是「挂上去」）。左栏、条目页、看板都照这一条。旧的 `resolve_drop`／`drop_target`／`prepare_drop` 留着，等于不按 ⌥。
- **挂到这个条目上新建**（`data.rs` 的 `creation_attached`、`menu.rs` 登记的 `EntryAction::NewAttached`）：条目页第二块的「＋ 新建」直接建一个「未命名」并打开，建好的条目挂在这个条目上，住处照它的「新条目住在」。
- **设置那一块**（`category.rs`）只剩「默认模板」「显示」「格式快捷输入」；「自动链接」「收别处的条目」「新条目住在」挪到条目页两块的块头和设置行。「泳道」的标签去掉了。
- **看板的位置**：拖动写在这个层级的范围（`layout.put` 的 `scope` 是层级 id），读的时候以前用的是另一个字符串，拖完重开就回到默认位置；现在读写同一个范围。2026-12-04 起「全部」的看板记在 `root`、成书 Tab 的记在 `book`（`panel::v3::board_scope`）；之前这两处的范围是空的，书目拒收，拖了不留。见文末「r1204 左栏的两组摆法」。

- **T9 拖挂着的那一行**（2026-11-16 定，任务书第 56、60 条；`data.rs` 的 `resolve_hung_drop`、`Drop::{MoveMembership, DetachMembership, ReorderMembership}`）：左栏树里挂着的行画点线（`v3-hung-guide-<宿主>-<条目>`），排在宿主下面住着的之后。拖它住处都不动：放到同一组（同一个宿主下）另一行的上半或下半是调先后（`membership.add { order }`；宿主在视图里改它所在的第一个视图的刻度，不在视图里改归属自己的 `pos`）；放到另一个收别处条目的条目上是换一处挂（`membership.add { from_host }`），按住 ⌥ 是多挂一处、原来那一处留着；放到底栏另一条泳道上是换一处挂（`timeline_view.place { from_host }`），按住 ⌥ 多挂一处；放回它自己住的那个条目上是摘名（`membership.remove`）；放到不收别处条目的条目上不接。调先后只在列表照这个先后显示时接：宿主在视图里（刻度）或看法是「手动」；宿主不在视图里、按修改时间、创建时间或名字看时，挂着的行和住着的行一样不接调先后（`LevelDisplay::hung_can_reorder`，2026-11-17 审 T9 时补：原来照接，写进一个看不见的先后、多一步撤销）。这几个参数只给作者的界面用，数据层的规则和撤销见 kernel-v5 第 18 节「T9 交回」。测试：`tests/v5_t1_lists.rs` 的 `hung_rows_in_the_left_tree_draw_their_guide_after_what_lives_there`、`a_hung_row_takes_no_order_drop_under_another_sort`，`dr-view-timeline/tests/v5_t4_views.rs` 里从左栏真拖挂着的行到泳道、把泳道上的卡片真拖回左栏摘名。
- **同一本书再给一次不重排**（2026-11-17 审 T9 时补）：左栏每一帧都重画，铺满的 Tab 原来每帧都 `refresh`，整列重排、重量行高，按修改时间看时还在主线程读一遍正文文档的时间。现在 `LevelDisplay::refresh` 收到同一个书的快照（`Rc::ptr_eq`）什么都不做，`dr-shell` 的左栏只在书换了时刷新铺满和不铺满的显示（`v3/sidebar.rs` 的 `sync`）。`LevelDisplay::work_done` 给出排过几次、读过几次时间；测试 `a_list_given_the_same_book_again_does_no_work` 和 `dr-shell/tests/v5_t1_tabs.rs` 的 `a_filled_tab_refreshes_its_board_only_when_the_book_changes`（r1204 起铺满的 Tab 是看板，列表只在不铺满时）。

**删掉和改了期望的测试**（`tests/v3_levels.rs`）：`grouped_list_uses_primary_lane_once_and_keeps_unassigned_leaves`、`grouped_list_keeps_numbered_entries_whose_switch_is_on_under_their_lane` 删了（按故事线分组和「未归属」整段去掉），换成 `the_manuscript_list_is_only_its_tree`、`a_storyline_opens_to_its_chapters_and_a_chapter_on_two_shows_under_both`；`residence_tree_is_ordered_foldable_and_separate_from_membership` 改写成 `a_level_lists_its_tree_and_what_is_attached_after_what_lives_under_it`；`board_page_separates_members_without_changing_the_navigation_canvas` 改写成 `board_blocks_list_residents_and_attached_apart_and_a_tab_shows_both`。新增 `tests/v5_t1_lists.rs`（⌥ 拖动、既住又挂只列一次）。

## 内核 v5 · T5 图片字段占位与清除（2026-11-15）

`dr-view-elements` 的类型化字段视图（`TypedFields`）对 `FieldType::Image` 接入内置素材库活集合判定：

- 字段值为活文件时显示缩略图、文件名，并提供挑文件更换与「清除」；
- 文件（或其所在素材夹）进入最近删除，或因「撤销把条目放进最近删除」带回了已永久清除的文件 id 时，字段渲染为虚线占位：还在最近删除里的文件显示删除线原文件名、「恢复」（含被删祖夹恢复）与「清除」；已永久清除的文件仍保留「清除」按钮（把字段值写回 `null`），避免残留清不掉的断引用。回归见 `dr-view-elements/tests/v5_image_field.rs`。

> 2026-12-04（r1204，条目编辑页「砂笔」）：活文件那一种改了样子：图放在一个 112×140 的砂笔框（`dr_ui::components::Mount`）里，不再写文件名；按一下框在指针下出单子挑图，单子第一行「未设置」就是清掉（原来的「清除」按钮只留在虚线占位那一种）。虚线占位、恢复、清除照旧。见 [k4-g1-pages.md](k4-g1-pages.md) 的「条目编辑页：纸片一摞、砂笔小控件」。

## 内核 v5 · 故事线悬停卡上的「新建」（2026-11-16）

**大白话。** 故事线（只开着「收别处的条目」、不开层级）悬停卡上的「新建」以前每次都失败，新建框一直显示「Your changes could not be saved」：它把新条目当成住在故事线下面，数据层拒绝（`V3-LEAF-NO-CHILDREN`）。现在和条目页「挂在这里的条目」那块的「＋ 新建」一样，新条目挂到故事线上，住在故事线的「新条目住在」说的地方（`kernel-v5.md` 第 16 节「挂到一个条目上新建时一定挂名」）。只开层级、或两样都开着的条目，悬停卡上的「新建」照旧住进去。SC 一路（`v5-sc-scenarios`）跑场景时查出，`v5-sc-fixes` 一路修。

- `data.rs` 的 `Creation` 多了 `attach`：`creation` 在新建的上下文只收别处的条目、不是层级时为真（就是原来已经算出的 `is_host_only`），`creation_attached` 永远为真。`menu.rs` 的新建动作按 `attach` 选 `host` 或 `parent`。
- 场景 `k4-g2-actions`、`k4-g2-review-drag`：悬停卡「新建」那一步的 `pending` 去掉，从悬停卡走挂名新建。原场景的住处改动、提交被拦和重试针对旧起名框，新入口改见下一节。
- 测试：`tests/v3_actions.rs` 的 `new_on_a_storylines_card_attaches_the_new_entry`（GPUI：从故事线卡的「新建」建立，条目住在书稿下面、主归属是故事线、挂名记录在）；`creation_uses_home_and_atomic_membership_without_inventing_a_default` 加了 `attach` 的两句（故事线为真、分组为假）。

## 内核 v5 · 「新建」不先起名字（2026-11-18 作者定的）

[kernel-v5 第 15 节第 54 条](../kernel-v5.md#15-作者的答复与还没定的)定下的新建方式适用于左栏卡和条目页的「下面的条目」「挂在这里的条目」。要素全景原来用同一个起名框的「新建要素」也走这条动作。点击或在左栏卡按回车，就建一个「未命名」并把它固定打开。标题里的「未命名」已经全选，直接打字即可改名。离开页面时仍叫「未命名」的条目也会保留。模板使用当前层的默认值，默认值为空就建不带模板的条目。需要调整模板或归属时，从卡里打开原来的「换模板」或「归属到」。

- `menu.rs` 里的 `EntryAction::New` 按现有规则选择住进、同层或挂到宿主。第二块的 `EntryAction::NewAttached` 固定走宿主，住处由「新条目住在」决定。点击时重新核对项目和库，从当前读视图构造带守卫的 `entry.create`。住处和挂名在同一条命令内提交。等新条目出现在外壳的读视图后，调用 `focus_new_title` 和 `Open::KEEP.at_title()`。
- `v5_kb_keyboard.rs` 验证左栏回车和两个页内按钮。断言固定打开、标题焦点和选区、替换后保存、一步撤销改名和一步撤销创建，以及无默认模板的住进和按宿主默认值挂名。`v3_actions.rs` 验故事线卡的默认住处和模板，关页仍保留「未命名」，撤销创建也撤掉挂名。真窗口的 `k4-g2-actions` 和 `k4-g2-review-drag` 从悬停卡创建，再在条目页输入标题。

## AL 悬停卡里的「自动链接」（2026-11-24）

- 左栏条目卡（`menu.rs` 的 `add_entry_card_rows`）在「层级」下面一行「自动链接」：借「钩」图标，开着时带一圈，和「层级」那一行一样（`checked`），按下去是 `entry.set_auto_link`，出错走 `dr_shell::v3::page::set_auto_link`：重名时说清哪个名字、和哪个条目撞了，别的「未能保存」（2026-11-24 AB）。
- 「设置」那一块照旧只有「默认模板」「显示」「格式快捷输入」；按层的「自动链接」在条目页「下面的条目」块里，条目自己的在页最下面（[m03-page.md](m03-page.md)）。
- 规则在 [kernel-v5.md 第 16 节「自动链接」](../kernel-v5.md#自动链接)。

## r1204 左栏的两组摆法（2026-12-04）

（2026-12-05 作者定：平时的三选一去掉，只剩紧凑索引，见下面「r1205 左栏只剩紧凑索引」；这一节平时的那一半只是当时的做法。）

**大白话。** 左栏平时多了一个三选一：列表、紧凑索引、网格，在 Tab 行下面那一行、条目数后面（成书 Tab 只有列表和网格）。紧凑索引照 0.1 的名字小格，铺到整棵树：层级还是一行，照列表缩进、折叠，住在下面、自己不带下层的条目是一块块等宽的名字小格，一行排满再换行；挂着的仍是带点线的一行。网格是这个 Tab 自己的条目，层级也画成一格，一行排满再换行，挂着的从新的一行开始（作者：「grid模式不能横向平铺」）。铺满只剩看板、岛屿、关系；看板上 Tab 里的条目都在，每个层级一列，层级的卡在顶上、住在它下面的条目往下排（作者：「board现在是坏的。只显示层级，底下条目都没有。」）。规则见 [栏的铺满](k4-panel-fill.md)。

- **两种新显示**（`panel.rs`）：`Display::Compact`（登记名 `compact`，`tab_fill::COMPACT_DISPLAY`）和 `Display::Tiles`（`tiles`，`GRID_DISPLAY`）只给左栏用，不是条目「显示」的值。紧凑索引排行和条目页的网格一样（`rows_sorted` 里层级是 `Row::Entry`、叶子并进 `Row::Tiles`），网格是 Tab 自己的条目全进 `Row::Tiles`，挂着的那几行带 `host`（画的时候照挂着的行处理，拖它是换挂）。两种都照作者拖的先后、都能拖着调先后，键盘照画出来的格子走（`Display::ordered`、`LevelDisplay::walks`）；网格没有折叠，Tab 下面那一行不出「全部展开／收起」。
- **切换与记忆**（`dr-shell` 的 `v3/tab_fill.rs`、`v3/sidebar.rs`）：`UnfilledLayout`（列表、紧凑索引、网格）记在本机 `BookLayout.tab_unfilled_layouts`，`FillLayout` 只剩看板、岛屿、关系；两边都用 `lenient_choices` 读，以前存的铺满列表、网格读作没选过，书的其余布局照读。没切过的 Tab 照条目的「显示」：`UnfilledLayout::default_for`、`FillLayout::default_for`。左栏的显示按「挂在哪 + 摆法」做键（`display_key`），换摆法时重做；重做前把收起了哪些层级读出来（`Rendered::folds`，`LevelDisplay::set_folded`），新的列表或紧凑索引照样收起，网格不折叠、照样传过去（`Sidebar::kept_folds`）。
- **看板**（`board_cards`、`board_scope`）：条目页的两块和成书 Tab 照旧三张一行；左栏 Tab 的看板第一列是直接住在 Tab 下面、不是层级的条目和挂在 Tab 上、住在 Tab 外面的，之后每个层级一列（树的先后、深度优先），层级的卡在顶上，住在它下面的叶子、挂在它上面而住在 Tab 外面的接着往下；一张卡只出现一次。拖过的位置照旧压过默认位置。「全部」的看板记在 `root`、成书 Tab 的记在 `book`（之前是空范围，`layout.put` 拒收，拖了不留）。
- **列表滚动**（作者：「傲慢与偏见这种书左栏列表滚动感觉卡卡的」）：列表滚动时每一帧都把看得见的行重画一遍，每个层级行画自己行尾的「＋」前都要问一遍「这里能不能新建」，问一次就把整本书的条目和模板转一遍格式（`data::v3::creation` → `Graph::of`）。傲慢与偏见的章都是层级，一帧要问几十遍，采样里这部分占了左栏画一帧的两成多。现在每一行对同一本书只问一次（`LevelDisplay::quick_add`，按工作区的书 `Rc` 记住答案，书换了才重问），点「＋」时照旧拿最新的书。release 构建、开着一章、每帧滚 40 像素：书稿 Tab（64 行）画一帧的 CPU 时间中位数约 10.8 → 8.1 毫秒，「全部」全展开（211 行）约 12.2 → 8.3 毫秒；机器很忙（负载 23–27）时量的，只看相对，细数见 r1204 C 路交回报告。没加进 `dr-testkit` 的测量套件：那里不起窗口、不画界面。
- **测试**：`tests/left_layouts.rs`：没铺满时「全部」从列表点开关换到网格（开关在默认栏宽下整个露出、Tab 自己的条目一行几格并排）、紧凑索引（层级是行、章是并排的小格）、换 Tab 再回来还是紧凑索引；铺满的看板上幕的卡在顶上、章在它下面同一列，下一层另起一列；在「全部」的看板上拖一张卡，位置写进 `root` 并画在放下的地方；看板每个条目只一张、挂着的住在 Tab 里时只在住处那一列；`a_level_rows_plus_asks_once_for_each_book`：同一本书重画十几帧，层级行的「＋」不再重问，书改了（改一个幕的名字）才各问一次（去掉记住的答案即红：258 次涨到 450 次）；`switching_the_layout_keeps_what_was_opened`：列表全展开、换到紧凑索引还是全展开，收起第一幕、经过网格回到列表只有第一幕收着（不带过去即红）。`tests/ui_polish.rs` 的 `a_grid_tab_opens_on_the_grid_and_an_island_tab_on_the_compact_index` 换掉了原来「网格和岛屿共用分类框紧凑索引」那一条；`v5_kb_keyboard.rs` 里岛屿 Tab 的落点和网格走法跟着改（见交回报告）。`dr-shell/tests/ui_polish.rs` 的 `every_choice_of_both_switches_survives_round_trips_and_device_restore` 换掉原来五种铺满选择往返那一条。

## r1205 左栏只剩紧凑索引（2026-12-05）

**大白话。** 作者在 r1205 原型上定了左栏的四处（「都按推荐。左栏也按推荐。」）：左栏平时只剩紧凑索引，列表和网格去掉，条数那一行不再有切换；紧凑索引补上 0.1 的砂笔框，只框直接住着条目的那一层（每一卷、每个分类、构想、文本素材），层级名嵌在框的上边，框里是名字小格，按名字长短排；书稿、要素、故事线这种下面只有层级的仍是树里一行。树的左边多了 VS Code 那样的竖线：一个层级下面的行连成一条，住着的细实线、挂着的竖点线；第一层下面的线一直在，更深的线指针移过去才淡入。成书 Tab 照旧是它自己那份成书顺序的列表。条目页「下面的条目」那一块这一轮不动。细则在 [K4](k4-panel-fill.md) 第二段。

- **显示**（`panel.rs`）：`Display::Tiles` 和它的登记名 `tiles`（`GRID_DISPLAY`）去掉；左栏只用 `Display::Compact`（`compact`）。`Display::Grid` 留给条目页的网格（等宽列，`grid_lines`），`Display::List` 留给条目页的列表。
- **排版**（`panel/v3/index.rs`）：`rows_sorted` 照旧给出树（层级是 `Row::Entry`/`Row::Member`、叶子并成一段 `Row::Tiles`），`index::lay_out` 再按栏宽把它排成画的样子：每一段名字小格按 `tile_basis` 分行（`index::lines`，放不下的长名字自己一行），每一行配一个 `RowLook`：内容从哪儿起到哪儿止、它左边的引导线（`Guide`：位置、点线还是实线、在谁下面、是不是一直显示）、它穿过的框（`FramePart`：哪一层的框、左右边、这一行有没有框顶或框底、两边的纹理从框顶算起排到了哪）、它是不是框的标题、它下面要空出多少给收口的框。列表仍是虚拟的：一个框由它穿过的每一行各画一截。`raw_rows` 存着从书里排出来的树，栏宽变了只重排（`lay_out`），不再读书、不再排序（`work_done` 不变）。
- **画**（`LevelDisplay::dressed`）：每一行先画框（`dr_ui::sand::frame_box::FrameSlice`，0.1 的 `frame-box.png` 九宫格，四角 12 px，四边照原大小重复，最后一段截断，两边从框顶起；不能照 CSS 的 `round` 拉匀，GPUI 画图不变形，拉宽的那段笔画会跑出 12 px 的边，栏宽 395 上下时框就没了上下两条线，2026-12-31 改），再画线（实线 1 px、墨 4 七成；点线 2 px、约 4.5 px 一个，每行取整数个），再放内容；标题那一行（`Shape::Legend`）是折叠箭头、记号、结构字的名字和「＋」，放在一块桌面色、只有名字那么宽的底上，盖住框顶那一截。长名字折行以后那一行比预计的高，画的时候记下差多少（`drawn`），它下面各行两边的纹理照实际高度接着排。
- **线的淡入**（`set_hover`、`guide_shown`）：指针在哪一行（它的键，例如 `书稿/第一幕`），它和它上面每一层下面的线淡入，0.16 秒（`GUIDE_FADE`），整条一起；离开那一段或离开树（`v3-index` 的 hover）就淡出。Tab 第一层下面的线 `always`，不淡。层级展开、收起时它的框整个淡入淡出（`frame_fades`，`motion::sand::FADE`）。
- **小格的宽**：紧凑索引里的小格 `flex-basis` 是 `tile_basis`、能长能缩（`flowing`），每行由 `lines` 先排好，所以不再换行；条目页的网格照旧等宽列、最宽 172。挂着的条目在紧凑索引里一律是一行，不再进小格，所以 `Row::Tiles` 不再带 `host`。
- **新动静记号**：2026-12-05 作者定（r1205 L2 交回「等作者的事」第 1 条答「都按推荐」，乙）：名字小格和框名的名字后面跟上行上那个「A」「M」小记号，Agent 或外部 Markdown 文件夹改过、作者还没看过的条目才有，收起的层级带上它下面的；画法和含义照原来的行（行、小格、框名共用 `unread_mark` 和 `LevelDisplay::unread_of`），字数仍不显示。排行给记号留位置：`index::lines` 拿到带记号的条目（`marked`），那一格按名字宽加 `MARK_ROOM`（22 px：6 px 间隔、记号两边各 4 px、一个字母）排，带着记号最宽也放不下的名字自己占一行（`too_long` 多了 `mark`）；哪些条目带记号变了，`LevelDisplay::render` 照新的重排一次（`laid_marks`），不重读书。
- **键盘**：名字小格照画出来的位置走（`grid_step`，网格去掉以后只给紧凑索引用），框里的也一样；在框的标题行按 → 进框里第一格。
- **无障碍**：名字小格和框名是按钮（Button），层级行照旧是 Group；整个紧凑索引是一个 Group，名字和铺满的看板一样是「条目」（`v3Shell.entries`，没有新文字）。同一个条目在主页「继续写」里也是按钮，读屏和真窗口场景都靠这个名字分清左栏的那一个（`dr-cli/scenarios` 的 `k4-g2-actions`、`k4-g2-review-drag`、`entry-trash`、`import-history` 找小格和框名时都加了 `within`）。
- **去掉的**：`dr-shell` 的 `UnfilledLayout`、`Sidebar::choose_unfilled_layout`、`unfilled_layout_selector`、`Workspace::set_tab_unfilled_layout`、`BookLayout.tab_unfilled_layouts`（存着的不读）、换摆法时带着展开收起的 `Rendered::folds`/`with_folds`/`kept_folds`、左栏树里挂着的行自己那一列点（`v3-hung-guide-…` 现在是引导线里那一行自己的点线）。
- **测试**：`tests/left_layouts.rs` 的 `the_unfilled_column_is_the_compact_index_with_frames`、`guides_run_down_the_tree_and_the_deeper_ones_come_with_the_pointer` 是新的，`a_tile_carries_the_rows_change_mark_after_its_name`、`a_frames_name_carries_the_rows_change_mark_after_it` 也是（外部 Markdown 文件夹改过一章、一个幕，「M」跟在小格、框名的名字后面、同一行，别的格子没有；一个只在不带记号时放得下的名字带上记号后自己占一行、不截断，排行不留位置即红），`a_long_name_in_the_compact_index_takes_a_line_and_wraps` 加了一条「一行只剩一个短名字时它占满这一行」，`switching_the_layout_keeps_what_was_opened` 去掉；`tests/ui_polish.rs` 的 `every_display_opens_on_the_compact_index_unfilled` 换掉 `a_grid_tab_opens_on_the_grid_and_an_island_tab_on_the_compact_index`；`v5_kb_keyboard.rs` 的 `the_compact_indexs_tiles_are_walked_by_where_they_are` 换掉 `a_grid_is_walked_by_where_its_tiles_are`；`v5_kb_keyboard.rs` 的 `the_arrows_walk_fold_and_go_in_and_out` 改成在书稿 Tab 的框里走章的格子（→ 下一格、↓ 出到下一行、← 第一格回幕），`the_keyboards_card_floats_beside_its_row` 不改，靠 `SidebarCard::edge` 让格子的卡照旧浮在栏外；`tests/ui_polish.rs` 的 `the_compact_indexs_tiles_go_by_their_names_and_fill_each_line` 换掉 `the_compact_indexs_tiles_stand_in_columns`（P4 甲的等宽列推翻）；`v5_t1_lists.rs` 的树改成紧凑索引，挂着的行的点线跟着改成紧凑索引的（住着的条目是格子、没有点）；`dr-ui` 的 `sand::frame_box` 有三条单元测试（整框四角和边接得上、分两截画和一整块画两边纹理一样、比两个角还窄的框不画）。每条改了什么、为什么，见 r1205 L2 交回报告。

### 2026-12-16：左栏顶栏全部展开/收起按钮与审阅对齐高亮变色机制

- `dr-shell/src/v3/mod.rs` 的 `Rendered` 新增 `CollapseAllState { has_foldable, any_expanded }`、`on_collapse_all_state` 与 `on_observe`；`dr-view-elements/src/panel.rs` 的 `LevelDisplay::collapse_all_state` 与 `collapse_or_expand_all` 共用可折叠层级枚举。
- `dr-shell/src/v3/sidebar.rs` 的左栏工具条切换按钮（`v3-collapse-all`）与右栏审阅/素材库统一：任一层级展开时高亮强调色（`.accent()`）且提示「全部收起」（`v5_files::COLLAPSE_ALL`），全部收起时回落中性墨色且提示「全部展开」（`v5_files::EXPAND_ALL`），当前 Tab 无可折叠层级时禁用；`Sidebar` 通过状态差分观察器监听树视图通知，单独折叠/展开任一层级即时刷新按钮状态且不触发悬停重绘；移除不再使用的 `leftSidebar.actions.collapseAll` 拷贝键。回归：`dr-view-elements/tests/left_layouts.rs::left_sidebar_toggle_all_tracks_expanded_state_and_reacts_to_single_fold`。

## r1217 SH：写作状态、「移动到…」、列表筛选（2026-12-17）

0.1 有、`next/` 条目操作里缺的三样，照作者 2026-12-17 定的补回来。

- **写作状态在悬停卡和「⋯」里改**（作者：「写作状态放三点按钮和悬停卡里可改」）。条目模板里有一个字段被标为写作状态（字段模块的 `status_field`），而且这个字段声明了选项，悬停卡就在动作行下面、删除上面多一节：节名是这个字段的名字（写书模板是「写作状态」），一个选项一行（草稿、已完成、已弃用，是 0.1 的叫法和砂笔图标；作者自己加的选项照写），选中的那一个带静止环，单选。条目页「⋯」里同样一节、同样的节名。点一下写进这个字段（`module.set_field`），⌘Z 一步回去。模板没有这样的字段就没有这一节。凡是条目悬停卡出现的地方（左栏、底栏卡片、看板、群岛）都是同一张卡（`dr-shell/src/v3/card.rs` 的 `status_rows`），所以一处做了处处都有。读字段的是 `BookV3::entry_status_field`。
- **选择框关掉以后键盘回哪里**（2026-12-28）：「移动到…」「归属到」「换模板」从左栏的卡上打开的，关掉（选了、没选都算）键盘回到那一行；条目搬走了就跟着它到新的地方，那里收着才停在上一层。原来一律进正文，接着按 ⌘Z 撤掉的是正文里的字。
- **「移动到…」**（作者：「搬条目加移动到」）。悬停卡和「⋯」里「归属到…」下面一行，打开和「归属到」同一个样子的选择框（`dialogs.rs` 的 `EntryMode::Move`），点一行或 ↑↓ 回车就搬过去（`entry.move`），⌘Z 一步回去（外壳本来就给 `entry.move` 出「移动 · 名字」的撤销提示）。候选（`data::v3::move_targets`）：最上面一行「全部」，就是这个 Tab 的最外层，条目放得进去才有；下面照左栏的先后列出层级开着、`check_entry_move` 准它住进去的条目（它自己和住在它下面的不列，模板定的「只能住在哪里」照旧挡着），每行后面淡淡地写出这一行的上级路径；它现在住的那一处带勾、不能点，↑↓ 跳过它。只剩现在住的那一处可去时，卡上这一行变淡、点不了，「⋯」里不列。
- **层级页列表的筛选**。层级页的列表和网格，排序那一行右边多一组分段按钮。出哪一组看列出来的条目带什么模块：有一个条目带「计入字数和导出」的正文（成书正文），就是 0.1 故事线页的「全部 / 已写 / 未起」，已写＝成书正文有字；没有成书正文、但有正文、字段或键值表，就是 0.1 类目页的「全部 / 已填写 / 未填写」，已填写＝有一个字段或键值表的一行有值、或正文有字；都没有就不出这一组。筛的时候留下合条件的条目和它们上面的层级行，网格里的小格也照筛。筛选不记住，换页回到「全部」。左栏和「挂在这里的条目」那一面不出筛选（`LevelDisplay::filters`）。
- **测试**：`tests/sh_entry_ops.rs` 三条：`the_status_is_chosen_on_the_card_and_the_more_menu`（卡上三行、节名、静止环、⋯ 里同一节、点了写进字段、撤销回去）、`move_to_picks_where_an_entry_lives_with_the_keyboard`（候选、不列自己和下面的、选择框画出来、↓ 回车搬到第二幕、撤销回第一幕）、`a_level_list_narrows_to_written_or_filled_entries`（书稿出「已写 / 未起」、要素层级出「已填写 / 未填写」、筛出来的行）。

