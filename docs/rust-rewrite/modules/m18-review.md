# M18 审阅：批注与 TODO

## 内核 v5 T9

用右栏整月按钮铺满审阅。原有按条目分组、来源和状态筛选依旧在同一处，宽了自动把分组排成多列。清单项继续收在各组里。切到统计或 Agent 恢复为侧栏。

见[栏的铺满](k4-panel-fill.md)。

**2026-11-17，RD。** 「当前」按批注直接所在位置筛选，铺满仍沿用右栏审阅。批注的 `body` 读作 `{ text, links }`，链接指向条目。写命令可收纯字符串或带选定条目链接的对象。清单和标记投影携带同一行的正文链接。审阅卡目前显示文字，链接的点击和 @ 编辑由 RL 接入。参见 [RD 交回](../kernel-v5.md#rd-交回项目关系与带链接的短文字2026-11-17)。

**2026-12-28，没保存的批注留着草稿。** 批注撰写框里写了没保存的字留在这台电脑上（`local_state` 的 `comment_draft`，一处一份：正文、整条目、整模块、图上的框各自的），停手 0.4 秒记一次，退出、关窗、换页都不丢；在同一处再打开撰写框，字还在。保存成批注、按「取消」或 Esc 以后草稿就没了。草稿不同步。

**2026-12-31，桌面上点批注正文就地写，「展开」在圈旁边和悬停菜单里，展开和铺满都带上下段落。** 作者定的，只改桌面；手机照旧（那颗按钮常驻，一条一页），只是图标从「全屏」换成朝下的箭头，和桌面同一个。

- **点批注正文，就在原地写。** 卡片不展开、大小不变（`card` 里的 `review-card-field`，和手机就地写用同一个输入框 `page_field`），光标落在点的那个字上。字比卡片露出来的多，就在框里滚（`CommentEditor::set_max_height`，高度还是收起时的那几行，或者作者拖出来的高度）。Esc 或点别处存好、回到只读。悬停菜单的「编辑」、键盘的「编辑」也是这样。写的时候指针在框上，悬停菜单不出来。
- **「展开」有两处**：指针停在卡片上时，圈左边露出一颗朝下的箭头（`expand_button`；清单行也有），指针走了就没有，位置一直留着，露出来时卡头不动；悬停菜单里「解决」上面也有一行，展开以后同一行叫「收起」，⇧F10 打开的键盘菜单里也有。展开以后卡头那颗箭头朝上，按了收起，合上时淡掉。双击正文以外的地方也展开，双击展开后的卡头收起。工具条上的「全部展开 / 全部收起」没动，那样展开的卡只多出上下段落，不放大输入框，也不抢光标。
- **展开的卡**（`open_out`）：批注那句话标亮、放在中间，它所在的段落和前后段落往上下铺开，到边上淡出去；高度是这一列的 36%，夹在 110–340 px，文字不够就按文字的高度（`panel/passage.rs` 的 `opened`、`Look::beside`，手机一页上的是 `Look::page`，同一段代码）。下面的输入框占这一列剩下的高度（`body_room`：至少 120 px；字少时最高 560 px，字多了才用满），光标在字尾、一展开就看得见；字更多就在框里滚，卡片不再长高，原文一直留在上面。只读、写、合上三种样子一样高，停在同一处（共用一个 `ScrollHandle`，`body_scroll`），滚到一半点字，光标就落在那个字上；滚轮在框里到了头才带动列表。展开的过程中列表跟着走，整张卡都在看得见的地方（`follow_opening`）；光标要求滚动时，列表隔一帧自己滚过去，不在排版时照 GPUI 的办法滚：那样列表一帧排两遍，GPUI 0.3.0 不收回第一遍登记给读屏的控件，调试构建会因编号重复停下。前后没有字的（字段、格子、整个条目、原文没了）照旧只显示引文。清单项不能在这里写，展开只看原文。
- **一次展开一张**：再展开一张（按钮、菜单、双击都算），上一张自动收起，写的字先存好；退出铺满时带回来的那一张也算（`put_back_opened`）。「全部展开」不受影响，想通读时用它。
- **铺满时右边的编辑区**，引文那一块换成同样的上下段落，「查看原文」还在。
- 前后段落在指针停到卡片上时就先读好（`want_passage`），两端共用一份，正文变了会重读。
- 顺手修好：收起的卡片说是露四行，默认字号下其实只露三行、底下空一行。行高要取整，`collapsed_rows` 以前没取。
- 回归 `tests/review.rs`：`a_card_is_opened_from_its_menu_with_the_prose_around_its_words`、`two_opened_cards_name_their_controls_apart`、`a_card_under_the_pointer_has_its_button_beside_the_ring`、`a_long_comment_opened_out_keeps_its_prose_in_sight`、`the_words_of_a_card_are_written_in_where_they_stand`、`the_sheet_has_the_prose_around_the_words`；下面 2026-12-14 那节里常驻的切换按钮、点正文先展开、双击或「编辑」展开、几张同时展开这几条不再算数。

**2026-12-30，手机上一条一页不再跟着铺满走。** 每张卡的圈左边一颗按钮打开它自己的一页，左上角返回单子里那一条；一页页就是单子筛出来的那几条（`panel/phone.rs` 的 `open_page`、`close_page`、`phone_listed`）。规则在 [phone.md](../phone.md)「右栏的几块面板」。

**2026-12-25，「＋」的输入框总在看得见的地方。** 输入框是列表的第一行。列表滚到哪儿都一样，点「＋」就回到头上，光标在输入框里；半开、铺满、手机同一条规矩。输入框已经开着、又被滚走时，再点一次也回来，写了一半的字还在。以前只有手机这样，桌面上它开在看不见的地方。

**2026-12-25，分组那颗按钮叫「按条目」。** 铺满时排序和分组两颗按钮挨着，都写「按位置」；分组其实是一个条目一组（条目里各个模块上的批注都在它那一组，素材库文件、已删除、未挂载各自成组），九种语言改成「按条目」。排序那颗照旧。

**2026-12-12，r1212 批注卡片移除跳转箭头与「查看原文」直跳原文。** 移除审阅卡片右上角多余的向右跳转箭头（`→`），保留解决圆圈；卡片上的「查看原文」改为在可跳转时直接定位并跳回原文对应位置（`this.jump`），不再弹出原文快照浮窗（快照查看仍保留在悬停卡与铺满右侧临时编辑区中）。同步为浮动撰写框与内嵌撰写框补齐 `glass::surface(Ground::flat(...))` 并清零 `.border_1()`。

**2026-12-11，r1211 铺满态右侧临时编辑区。** 审阅铺满模式下单击任意批注卡片或清单行，直接展开复用 `dr_ui::components::sheet` 的右侧临时编辑区（最小宽 `400 px`，只和列表并排（2026-12-23 去掉「并排 / 浮动」切换），可以关闭，不提供「在标签页打开」及工作区独立编辑器/标签页）：支持正文实时编辑（`LinkedArea`）、解决/重开、跳转原文、重绑/解绑、原文快照展开、转交 Agent 与删除；清单项保持只读并提示在正文中编辑（`v3Review.taskEditInProse`）。按 Esc 先关临时编辑区再退出铺满；左侧分组的列数随剩余宽度重排，点的那条批注留在点它时的高度（`held_in_place`），关掉也一样。同步迁移至 `Density::rail()`、移除卡片外层 `glass_box.opacity()`，并将分组头升级为 `Drifting Serif Bold`。

**2026-12-09，r1209 审阅卡片头部收敛。** 去掉审阅卡片顶部的多余空白：位置标签（如「正文」、模块名）与来源词放在卡片第一行左侧，与右侧的跳转箭头（`→`）和解决圆圈（`○`）同一行水平对齐（卡片内边距收紧为 `px 10 / py 8`，摘录与正文去掉多余左缩进）。

2026-11-08，第一个里程碑；同一天第二个里程碑（来源悬停卡、多行输入、全书视图里写批注，见[下面](#第二个里程碑)）和第三个里程碑（来源卡挪到卡旁边、加「原文」，见[下面](#第三个里程碑)）。计划见 [modules.md 的 M18](../modules.md)。审阅标签和批注撰写框在新 crate `next/crates/dr-view-review/`；正文上的那一半（批注砂笔、TODO 关键字、滚动条刻度、`TODO:` 投成 TODO、撤销后重新锚定）在 `dr-editor` 的 `decor` 模块，写在 [f4d-render.md 的第二轮](../foundations/f4d-render.md#第二轮接进-drifting)。两边通过 `dr_editor::decor::ReviewFocus` 说话。外壳里挂了七处，逐条列在下面。

## 数据层第八步：去掉优先级、清单项都是批注、整条目和整模块的批注（DY，2026-11-15）

大白话：批注没有优先级了；任何条目正文里的清单项各是一条批注，正文打勾就是解决、解决就是正文打勾（撤销一步回来），改字跟着改，删掉那一行批注跟着删；能对整个条目、整个模块写批注；媒体模块里的区域批注按文件指。界面还没按新的样子做（T6），这里只去掉了写入和卡片上的优先级，编辑框按文件写区域批注。

- 测试：`dr-workspace/tests/editor.rs` 的 `checklist_items_are_comments_whose_tick_is_their_status_both_ways`、`a_checklist_item_is_one_comment_on_every_device_and_a_late_tick_waits`，`tests/commands.rs` 的 `comments_on_a_whole_entry_and_a_whole_module_persist`；`comments_with_anchors_and_metadata` 原来断言优先级照存，改成断言列出来的批注没有优先级。

## 做了什么（大白话）

1. **右栏「审阅」标签有内容了。** 上面一排三选一（全部 / 批注 / TODO），右边一个「当前」开关：开着列直接附着于当前对象或经通用关联指向它的批注/TODO（本轮收尾补齐后者），关着列全书的。下面按位置分组：每一章、每条构想、每个要素一组，组名是它的标题；最新的那条所在的组排最前，组里最新的在上；没挂在任何东西上的排在后面（「未挂载」），挂的东西已经删了的单独一组（「已删除」）。已解决的折在最底下「已解决（n）」里，点开才列。
2. **卡片。** 没有底色，只有一圈静止的素玻璃细线，指针进来时玻璃跟着漂；类型词（「批注」「TODO」）用批注色或 TODO 色，这是卡上唯一的颜色。锚在正文上的卡先引它锚着的原文（淡一档、缩进一点），下面是批注本身。右上角是一个箭头（跳到原文）和一个按钮：TODO 是一个圆，批注是「解决」/「重新打开」文字按钮。
3. **在原地编辑。** 双击卡上的正文，变成一张稿纸色的小纸片可以写（第二个里程碑起是 F5 的多行输入：回车换行、⌘↵ 存、Esc 放弃），写的是 F3 的 `comment.update`。
4. **完成 TODO 画上勾。** 点那个圆，`comment.update` 把它标成已解决，同时圆里从左到右画一道勾（0.38 s，和正文里砂笔沿行重画同一个时长）；撤回时勾退回去。卡随后挪进「已解决」。
5. **指着卡，正文里那道砂笔加深；指针停在正文的砂笔上，对应的卡亮起来。** 点箭头：外壳打开它所在的章节，编辑器把光标放到它开头（带进视野），这道砂笔沿着行重画一遍，直到作者在正文里点一下或打字。点滚动条上它的刻度也一样。
6. **批注撰写框跟着选区出现。** 正文里选中一段字按 ⌘⌥M（Windows 是 Ctrl+Shift+M：那边 Ctrl+Alt 就是 AltGr，德语、北欧、荷兰、美式国际键盘上和 M 一起按是打「µ」，会盖掉选中的字，2027-01-01 改），选区最后一行下面 8 px、和选区起点对齐处浮出一张平的卡：「批注 | TODO」二选一、一张稿纸色的小纸片（三行高，多行输入）、「取消」文字按钮和「保存」主按钮。回车换行、⌘↵（Ctrl+Enter）存、Esc 关，和旧版一样。存下的批注锚在选中的字上（`comment.create` 带 `range`），写下就算「选中」，正文里这道砂笔立刻沿行画出来。撰写框贴着窗口边时自动收进窗口里（留 12 px）。
7. **多段批注画成干笔砂痕。** 锚点跨好几段，每一行都铺一道干笔，行尾有笔自己的干尾，不是一整块矩形。这是 F4d 画层本来就会的，这次交上了真的锚点。
8. **`TODO:` 和 `待办:` 自动变成 TODO。** 段首写 `TODO`（不分大小写）或 `待办`，后面跟空格、`:` 或 `：`，这段的其余文字就是一条 TODO：关键字换成 TODO 色，光标离开这段（或编辑器失去焦点）时投成审阅里的一条 TODO（F3 的 `todo.project`），卡上的原文就是这一段。

## 定下的事

- **「当前」跟的是当前标签**（`ws.nav.current()`），不是光标所在的章。
- **完成 TODO、解决批注都只是改状态**，不删；已解决的随时可以「重新打开」。
- **快捷键 ⌘⌥M 跟着键盘走**：在正文里，作用于有焦点的那个编辑器（单章或全书视图）的选区，没选中字时什么也不做；在字段、键值表一行、补丁、情节格子里，在那一处下方打开撰写框；别处什么也不做。选区浮条上的「添加批注」（F4 的 `CommentRequested`）打开同一个撰写框。
- **审阅卡和正文的高亮走一个全局状态**（`ReviewFocus`：指着哪些卡、正文里指着哪些砂笔、最近一次「跳到」哪条），两边都只读写它，不互相持有。

## 外壳（dr-shell）里的挂接点

| 文件 | 改了什么 |
| --- | --- |
| `Cargo.toml` | 依赖 `dr-view-review`；加了截图示例 `m18-capture`（`capture` 特性） |
| `src/lib.rs` | `dr_view_review::init(services.library.clone(), cx)`；`keymap::add_bindings(cx, dr_view_review::bindings)`；退出前 `dr_view_review::release(cx)` |
| `src/workspace/sidebar.rs` | `RightTab::Review` 画 `dr_view_review::panel(…)`，给它一个 `Opener`（箭头调 `open_review_target`） |
| `src/workspace/mod.rs` | `mod review;`；`Workspace` 加字段 `composer: Option<review::Composer>`（初始 `None`）；根上 `.on_action(cx.listener(Self::on_new_comment))`；渲染里 `.children(self.composer_overlay())` |
| `src/workspace/review.rs`（新） | `open_review_target`（按 `NavTarget::key` 打开标签、关掉通览）、`on_new_comment`（找有焦点的编辑器，单章或全书）、`on_comment_requested`（浮条的「添加批注」）、`open_composer`（建撰写框、存完或取消后焦点回正文）、`composer_overlay`（`deferred(anchored())`，贴窗口边收进 12 px） |
| `src/workspace/editors.rs` | `decor_looks(theme, base)`；单章编辑器和全书视图建好时、主题或减少动效变了时 `set_decor_looks`；两种视图都订阅 `CommentRequested`；`TodoMarkers` / `AnchorsChanged` 两个事件只留调试日志（命令改由编辑器自己发） |
| `examples/m18-capture.rs`（新） | 截图 |

## 截图

`cargo run -p dr-shell --features capture --example m18-capture -- ../docs/rust-rewrite/modules`（在 `next/` 下；字体目录用 `DRIFTING_FONTS_DIR` 指过去）。离屏画整个外壳，书是 dr-testkit 的样例《慢钟》，打开第一章后让一个 Agent 用 `prose.replace` 改两处字。2 倍像素 2560 × 1600，压成 256 色，每张约 0.2–0.44 MB。

| 画面 | 浅色 | 深色 |
| --- | --- | --- |
| 审阅标签（全部、全项目）；正文里「她数了一遍，十七张。」是一条 TODO 的砂笔，第二段「，一下一下地」是 Agent 刚加的绿字，人物名是干笔下划线，「钟楼底下」是 Agent 改写的紫字 | [review-light](m18/review-light.png) | [review-dark](m18/review-dark.png) |
| 只看 TODO | [review-todo-light](m18/review-todo-light.png) | [review-todo-dark](m18/review-todo-dark.png) |
| 选中「没人来取的表」按 ⌘⌥M，撰写框在选区下面（多行的纸片） | [composer-light](m18/composer-light.png) | [composer-dark](m18/composer-dark.png) |
| 指针停在第二张卡（第十一章的一条批注）上：来源悬停卡贴在卡的左边（右边没地方）、顶边对齐，标题是第十一章，下面一张纸条是原文，再下面是编辑、解决、转 TODO、删除 | [source-light](m18/source-light.png) | [source-dark](m18/source-dark.png) |
| 通览全书：第一章的批注砂笔、Agent 的绿字和紫字、右边的刻度 | [book-light](m18/book-light.png) | [book-dark](m18/book-dark.png) |
| 素材笔记里的列表（F4d 第三轮）：圆点、第二级空心圈、序号、三种任务；第四轮起项与项挨紧（0.15 个字），下面一个代码块、一个提示框 | [list-light](m18/list-light.png) | [list-dark](m18/list-dark.png) |

## 数字

截图程序顺手量的（debug 构建，离屏，**只作参考**）。第一章 1039 字，第一个里程碑（负载 5.6）、第二个里程碑（负载 20）和第三个里程碑（负载 35–53，别的会话在编译）：

| 项 | 数 |
| --- | ---: |
| 打开到第一帧画上批注（锚点在持有者线程上解析） | 64.9 ms / 116.6 ms / 329.7 ms |
| Agent 写入到正文变色（结算记录 → 两版比对 → 光标 → 交装饰） | 13.8 ms / 20.3 ms / 84.1 ms |
| 换一次主题后交齐链接、建议、TODO 关键字、批注 | 2.54 ms / 4.86 ms / 8.57 ms |

第三个里程碑的数随负载涨了三四倍；这一轮在这几条路径上只多了排版时每段算一次 `para_set`，等空闲重测。

本轮更早几次在负载 27–50 下量到 128–382 ms、34–66 ms、3–20 ms，没有留。

## 测试

- `dr-view-review/tests/review.rs`（GPUI `TestAppContext`、真库）：
  - `the_tab_filters_scopes_and_groups_by_place`：三种筛选、「当前」只剩这一章、按位置分组未挂载在最后、别处新写的批注出现；
  - `a_todo_is_completed_and_a_body_edited_in_place`：完成 TODO 写进库并挪进已解决；双击编辑、回车存；
  - `the_arrow_opens_the_chapter_and_chooses_the_comment`：箭头交给外壳的是 `chapter:<id>`，`ReviewFocus` 记下跳到这条；
  - `the_composer_writes_a_comment_on_the_selection`：没选中不出撰写框；选中两字存成 TODO，锚在这两个字上，写下即选中；
  - `the_shortcut_is_a_keystroke_gpui_takes`：快捷键字符串 GPUI 认得（写错了会在启动时崩）；
  - `the_source_card_says_where_and_its_rows_act`：来源卡说出挂在哪一章、锚着的原文；没挂的说「项目级 · 未关联对象」；卡打开时读到原文快照、没改动；转 TODO、删除写进库。
- `dr-editor/tests/decor.rs` 的 `a_comments_original_passage_says_when_the_prose_changed`：原文是写批注时选中的字；别处改字不算改动，Agent 改了这几个字就算；没挂东西的批注没有原文。
- `dr-ui` 的 `overlay::tests::beside_goes_right_or_flips_left_top_aligned`：旁边的摆法右边放得下就放右边，放不下且左边更宽就翻到左边，顶边对齐，靠下时往上挪进窗口。
- `dr-shell/tests/workspace.rs` 的 `a_comment_is_written_in_the_whole_book`：全书视图里选中第三章开头两个字，⌘⌥M、写字、⌘↵，批注落在第三章那两个字上，全书视图画出它。
- `dr-view-review/src/model.rs`：筛选、范围、分组的顺序。
- 正文一侧的测试见 [f4d-render.md 第二轮](../foundations/f4d-render.md#第二轮接进-drifting)。

## 待协调

1. ~~浮条上的「添加批注」~~：第二个里程碑接上了（`CommentRequested` → `on_comment_requested`）。撰写框拿走焦点，浮条随之收起。
2. **M23（审阅与素材 ⌘⌥5）：** 列表、分组、卡片在 `dr_view_review::{model, panel}` 里，M23 的两列可以复用 `model::arrange` 和卡片。
3. ~~F5：多行输入框~~：第二个里程碑换上了 F5 的 `TextArea`。
4. ~~**还没做的：** 「交给帮手」（TODO 交给 Agent）等帮手搬过来再做。~~ 内核 v5 T6 做了：悬停卡「交给 Agent ›」（`dr-view-review/src/agent_bridge.rs`，见下面 T6 一节）；2026-12-17 起也能用键盘（⇧F10）。旧侧栏未找到优先级编辑入口，不把它当既有功能缺口；优先级已随 T6 去掉。~~原文~~、~~卡旁边~~ 第三个里程碑做了。
5. **原文的「已删除/改动」只比对选中的字。** 只存了段落快照、没存选中文字的批注（块级的 TODO）不比对，只显示快照；要比对得按块 ID 找回现在那几段（dr-doc 的段落视图能做，等需要时加）。

## 第二个里程碑

2026-11-08（F4d 第三轮的一部分）。

- **来源悬停卡。** 指针在一张审阅卡上停 220 ms，卡下浮出 dr-ui 的悬停卡（`HoverCard` + `CardBody`）：标题是它挂在的那一章、构想、要素（带那样东西自己的砂笔记号，章节按 id 取六枚印之一，和外壳一样），没挂的写「项目级 · 未关联对象」；锚了原文的下面一段是原文（没存下原文就说「没有保存原文摘录」）；卡底三组：编辑；解决或重新打开、转 TODO 或转批注；删除（危险色，F3 记了撤销）。正在原地编辑的那张卡不出悬停卡。
- **多行输入。** 在原地编辑和撰写框都换成 F5 的 `TextArea`，放在一张稿纸色、细线框的小纸片上；回车换行、⌘↵ 存、Esc 放弃。
- **全书视图里也能写批注。** ⌘⌥M 和浮条的「添加批注」在通览全书里都打开撰写框；批注写在选区所在那一章上（`CommentComposer::for_prose`，任何一个编辑器都行）。全书视图里也画批注、Agent 墨色和刻度（F4d 第三轮）。

## 第三个里程碑

2026-11-08（F4d 第四轮的一部分）。

- **来源卡贴在审阅卡旁边。** 和旧版一样（`right-start`）：顶边和卡对齐，放在卡右边；右边放不下、左边更宽就放左边。审阅在右栏，所以通常在卡的左边，盖住的是正文而不是审阅列表。dr-ui 的悬停卡加了 `HoverCard::beside()`，摆法 `Place::Beside` 归 dr-ui 统一的摆放规则（同样留 8 px 窗边、靠下时往上挪）。
- **原文。** 标题下面一张稿纸色的小纸条（旧版的 `.hover-card__quote`），正文字体、淡一档的墨：写批注时选中的那几个字；没存选中文字的，是批注当时跨过的那几段的快照（段与段空一行）。卡打开时才去后台读一次（书目文档里的批注、目标文档里锚点现在的字），读到的东西缓存 2 秒，卡再打开时过期就重读。现在锚着的字和当时不一样了（或者整段删了），纸条下面用索引字体写一行旧版的「已删除/改动」。
- 「交给帮手」等帮手搬过来再做。

## 代码位置

```text
next/crates/dr-view-review/src/
  lib.rs        init、release、panel、view、NewComment 和快捷键、Opener
  model.rs      筛选、范围、分组（不依赖 GPUI）
  panel.rs      审阅标签（ReviewView）：卡片、来源悬停卡、在原地编辑、完成的勾、跳到原文
  composer.rs   批注撰写框（CommentComposer）
next/crates/dr-editor/src/decor/   正文一侧（见 f4d-render.md 第二轮）
next/crates/dr-shell/src/workspace/review.rs   外壳的挂接
```


## 旧模块收尾：当前范围与来源刷新（2026-11-08）

对照旧 `ReviewPanel.tsx:135–170` 和 `domain/comment.ts` 的
`commentIdsRelatedToEntity` / `commentBelongsToEntity`：当前范围既看直接
目标，也看通用关联的 `comment → 当前结构对象`。此前 Rust 只比对直接目标，
未挂载 TODO 或在别处锚定的批注虽已关联，仍会从「当前」里消失。

本轮读取 F3 的内建通用关联，当前筛选取两种命中的并集，同一条只出现一次；
不把自定义关系或素材作为源的关系当成批注。关联只改变是否列入，分组和
跳转仍按批注实际所在位置。关系增删/类型变化、目标改名/删除都会刷新列表；
素材批注的来源也能读到标题、打开素材页并跟随改名。

保留 `model::arrange` 的旧签名，为调用方另加 `arrange_with_related`，不改
M23；卡片正文补上静态文本的无障碍标签，范围开关补复选状态和标签，
真窗口可点击「当前」并核对卡片是否出现/消失。
契约来自 `dr_testkit::samples::slow_clock`，覆盖关联动态增删、去重、来源
改名/删除和素材来源。窗口场景是 `review-current-associations.json`。
`cargo fmt --all --check`、全工作区 Clippy、全工作区测试（**1685 通过、
0 失败、22 忽略**）、`cargo xtask check` 与 `pnpm public:check` 均通过。
新增 1 项纯模型和 2 项 GPUI 契约通过。真实窗口场景 **33/33 步、0 待验**：
直接命中、两种关联命中、去关联消失、切回全书仍保留未挂载项，截图已检查，
最后正常退出。audit 0 漏洞、12 条既有提示；已有测量 stale 提示未手改。

**M18 仍未完成**：独立新建批注/TODO、关联选择器、按创建/更新时间排序、
平铺/分组、组折叠、本机偏好与窄栏工具行折叠仍在队列；帮手操作属于 M30/M31。

## K4 G4 v3 只读接口交回

此前已交整合者安排 F6／G2／K2 的接口继续由在做的负责方完成；11-10 起
缺少的小型公共接口可按共同规矩自行只增不改，并带测试列入交回。
`dr_view_review::v3::load` 只读 v3 批注；来源保留条目和正文模块，当前条目
不带模块时包含该条目的全部批注，带模块时只取该篇正文，另并入通用关联。
关联只影响列入，不改变实际来源或重复卡片。回收祖先后批注进入「已删除」组，
恢复后仍在原模块；模板移除模块但正文还在时保留来源。原文按精确文档解析
锚点，缺文档不创建空正文；不把保留内容改写成读到的投影。

G2 宿主入口为 `dr_view_review::v3_panel::panel(id, book, target, locale,
platform, open, marks, cx)`，`target: Option<v3::Target>`，枚举为
`Entry { id, module }`／`Material(id)`；`None` 为全书。`Open` 接收同一枚举，
直接转外壳 Target。`Marks` 回调按目标取模板的砂笔记号，返回 `Option<Kind>`。
现有卡片、筛选、分组、来源卡、已解决折叠复用；`ReviewView::listing` 的
v3 分组使用 `Place::V3`，不经过旧 NavTarget。异步读取核对书及请求序号，
条目树／模板变化也刷新 v3 面板；v2.2 保持原构造和命令路径。

**此次只读接口交回不代表可编辑审阅已经完成。** v3 面板的编辑、解决、转换、删除暂不
开放；不调用已知拒绝 v3 的旧命令，不做乐观成功。K2 接入版本明确的
`comment.*`（带 module 的创建、查询、锚点和重锚）、`todo.project` 后，再接
撰写框和逐字段写入，验证并发、冲突保留草稿与隐藏批注不丢失。
G1 的正文砂笔／TODO 投射、F6 的撰写框宿主仍由对应负责方接，不能由 G4
绕过内核。当前永久契约使用 testkit v3 Tiny 种子；本批主流程冒烟见
[M41](m41-export.md)，不代表审阅写入已验收。切换前统一功能验收由整合者安排；heavy、
截图目检与 UI 打磨按 11-10 新规暂缓。完整检查结果见 M41 的本次交回。

## K4 G4 写入续交（2026-11-10）

分支 `codex/k4-g4-book`，已合 main `9a2351a7`。批注按 Entry＋module 新建，逐字段
改文、解决／重开、转换和删除；提交中防重复，失败保留草稿，外部删除或筛选变化也不
吞掉编辑框。公共新增 `comment.create` 的可选 `anchor: AnchorBytes` 和
`Cx::read_prose_source`（与 K2 `04ffcb53` 同名、同签名、同实现）；只把新 anchor
路径接入同一次 holder 读取中的版本验证、游标解析、引用与段落快照，不改既有
range／block_id／reanchor 行为。前插保持原文；部分删除可写，全删、错误编码、异模块、
range/anchor 并传和过期来源观察拒写；重新观察后原稳定锚点可成功。

最终 fmt、Clippy（全 workspace／all-targets）、完整测试 **2176 通过／0 失败／22 既有忽略**、
xtask（审计 972 crate、0 漏洞、12 既有 notice）及 public（5536 文件）通过，九语同步检查通过。
全测使用 `CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=1 cargo test --workspace --locked --no-fail-fast`；
日志在忽略的 `next/target/g4-checks/`。审阅定向 23 项通过。副屏主流程 **23/23、0 pending**
见 M19，包含真实区域撰写框；稳定文字锚点由真实 GPUI 编辑器和内核契约验证，不把组件
测试当成正文宿主窗口验收。新文案为零，复用现有九语；没有删除 v2.2 测试。

待协调：F6 的 v3 正文撰写框宿主和 G2 的审阅侧栏继续按既定分工接入；
`CommentComposer::for_prose`／`ComposerEvent` 签名未改。K2 旧范围及重锚路径的返修
不在本批实现内，不能因新 anchor 通过便关闭第 62 批问题。切换统一正确性验收由整合者
安排；本批未做 heavy、截图目检或 UI 打磨。此前全测的目录快照、命令覆盖失败及
主页素材最近访问修复均保留记录（M19／M02），最终结果只来自最后完整轮次。

## 内核 v5：T6 审阅、各处下批注与交给 Agent（2026-11-15）

分支 `codex/v5-t6-review`，依据 [kernel-v5.md 第 7 节](../kernel-v5.md) 与批注定稿原型第十版。

### 做了什么（大白话）

1. **去掉待办种类与优先级。** 撰写框去掉「批注 | TODO」切换和 `set_todo`；卡片与悬停卡去掉「转成待办」；所有筛选和卡片均无优先级。
2. **各处怎么下批注。**
   - 正文选段照旧（浮条「添加批注」或 `⌘⌥M`）。
   - 字段、键值表一行、补丁：指着该行右侧页边出 `CommentPlus` 按钮，点击或有焦点时按 `⌘⌥M` 在该行下方打开撰写框。
   - 整个模块：指着模块名右侧页边出 `CommentPlus` 按钮（不加 `⋯`），在模块名下方打开撰写框。
   - 整个条目：稿纸右下角 `⋯` 菜单最上方（与左栏条目悬停卡共用 `pages::add_page_menu`）加「写批注」，在条目标题下方打开撰写框。
   - 情节规划：先点选格子，再点顶部工具栏「批注」（未选格子时禁用）。
   - 文件（素材库、正文嵌入）：悬停卡底部提供「写批注」与（图片/PDF）「框一块写批注」；查看器里拖拽框选写区域批注（PDF 记页码）。
3. **被批注处的砂笔与双向定位。** 字段值、键值行值、补丁标题、情节格子文字、整条目标题、整模块名下方画干笔砂痕（`sand::underline`），全书任一处有未解决批注的文件缩略图角落落一颗砂点（`sand::comment_dot`），不标条数。指着砂笔加深并点亮审阅卡（不出悬停卡）；点砂笔打开右栏审阅并滚到对应卡；点卡上的箭头打开目标位置并重画砂笔。原处删掉而条目仍在时，卡留在原条目组内，原文划掉并标「找不到原处」，箭头跳去该条目；换了模板、模块不在了也一样，卡上照写它在原模板里的名字，找不到名字，或几个模板叫法不同、说不准是哪个，就不写，不显示内部编号；正文文档尚未同步到本机时不误标「找不到原处」。
4. **审阅栏双排筛选、按条目分组与清单折叠。** 第一排状态（未解决、已解决、全部）配右侧「当前」；第二排来源（全部、手写、标记、清单、Agent、读者）。分组只按条目（独立文件批注归入各自文件组并跳去查看器），卡上标「模块名 · 那一处」（整条目不标，整模块只标模块名）。清单项（`origin = task`）在非「清单」筛选下按组收成一行「清单 n」，点击展开；清单卡与悬停卡不放「编辑」「删除」；标记投出的卡不引原文。所有卡片统一用右上角空心圆解决/重开（指上去出勾、点击沿笔画勾）。
5. **交给 Agent 与风车状态。** 悬停卡提供二级浮框「交给 Agent ›」，可附额外说明（可空），首次派发写入 `agent_conversation`，再次派发续接同一对话；Agent 完成后不自动改批注状态。派发后卡右下角空心风车以 1.6 s/圈逆时针匀速转，完成后 3 s 匀减速停稳并在 0.6 s 内淡入实心风车；点击风车切到右栏 Agent 打开该对话（左上角可回审阅），读后风车消失、悬停卡出现「打开对话」。Agent 思考动画全栏换成 68 帧「风·林·火·山」（8 fps，「已思考」停在第 57 帧山）。
   - 2027-01-01：**没接模型时**按「交给 Agent」打开右栏 Agent（那里写着缺什么、怎么接），写好的附言留着，下次点开还在。**圈着的字后来改过**，消息里除了原来的字（`quote`）再带上现在的字（`now`；选中整段重打的，给原处新写的那句，删掉了是空的），Agent 照现在的找；批注没锚在正文上、字没变时不带。**Agent 正答着时再交一次**，「补充」那一块写成「批注 · …」加正文，不露出 `[comment:…]`。
6. **素材库查看器列出三处批注。** 打开文件时右侧列全部批注：文件自身（整文件、框选区域）置顶，随后每个用到它的条目一组（媒体模块项、正文嵌入），带箭头跳去对应处，右栏审阅保持不变。

### 定下的事与实测数据

- **打开正文补投一次投影**：单章编辑器和整书视图打开含清单项或 `TODO` 标记的正文时主动发一次 `comment.project`（整书视图只对含清单项或标记的章发），补齐离线同步或 Agent 写入的清单项。
- **清单行打字耗时与防抖（重型种子最长章，清单行连打 24 字）**：
  - 改前（每字即时读全书批注投射＋即时链接扫描）：同步中位数 `6.300 ms`、`p95 = 17.221 ms`、`max = 19.770 ms`；含后台帧峰值中位数 `28.973 ms`、`p95 = 47.851 ms`、`max = 47.887 ms`（超过 16.7 ms 一帧）。
  - 改后（仅在清单/标记行增删或勾状态变化时即时投射，纯改字等光标离开该行、失焦或切章再投，链接扫描走常规 120 ms 防抖）：同步中位数 `1.647 ms`、`p95 = 2.571 ms`、`max = 2.886 ms`；含后台帧中位数 `2.413 ms`、`p95 = 3.588 ms`、`max = 4.712 ms`。
- **多设备同步写回**：改前被动打开的编辑器每收到一批远端正文同步会向书目回写 `1` 次；定为 `Origin::Sync` 时被动端只更新装饰、不发 `comment.project`（被动回写 `0` 次），仅由编辑端写入。

### 代码位置与验证

- 主要改动：`scripts/design-assets/brushicons.py`、`dr-ui`（`sand::underline`、68 帧 `thinking()`、风车资源、`HoverCard::keep_open`、`Segmented::pad_x`）、`dr-i18n`（`v3Review` 九语文案）、`dr-editor`（`decor` 投影与防抖、`embeds`/`material` 悬停卡与砂点）、`dr-workspace/src/commands/v3/comment.rs`（未同步正文不误标缺失）、`dr-shell`（整条目菜单、模块头批注按钮、`comment_underline`、Agent 桥接）、`dr-view-page`、`dr-view-elements`（字段/键值行/补丁批注与 `⌘⌥M`）、`dr-view-plot`（工具栏批注与格子砂笔）、`dr-view-material`（文件悬停卡与三处批注查看器）、`dr-view-agent`（`review_bridge` 与回审阅页头）、`dr-view-review`（`model`、`v3`、`panel`、`composer`、`agent_bridge`）、`dr-view-shelf-review`（TODO 计数回归测试）。
- 全套检查通过：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、全工作区测试（**2552 通过、0 失败、22 忽略**）、`cargo xtask check`（审计 975 crate、0 漏洞）、九语同步检查、`pnpm public:check`、`pnpm ci:contract:check`。副屏隔离 profile 真窗口冒烟 **42/42 步、0 pending**，四张截图目检通过并正常退出。

### 待协调

- **T5（`t5-files`）**：媒体模块缩略图与瀑布流合入时，直接复用同一套文件悬停卡两行（「写批注」「框一块写批注」）、`FrameScope` 与 `sand::comment_dot`。
- **T7（`t7-agent`）**：编辑器已负责打开正文时补发一次 `comment.project`；若后台无编辑器打开时 Agent 写正文后需即时在未打开章节的审阅栏看到新清单项，可在工具结算或 T7 侧确认是否另调一次投影。
- **T9**：`dr-view-shelf-review` 本轮仅保留最小编译与计数回归测试，待 T9 统一替换为各处「铺满」。

## 内核 v5 · 撰写框挡住它下面的东西（2026-11-16）

撰写框（`composer.rs` 的 `CommentComposer`）是一张浮在被批注处上面的卡：框出的区域、选中的正文、字段那一行。它的根现在 `occlude()`，按在卡上（输入框、按钮）只归撰写框，不再同时落到下面的台面或编辑器上把键盘收回去。查出的地方是素材查看器的框选批注（[M19](m19-materials.md) 同日一节，回归测试 `dr-view-material/tests/material.rs` 的 `the_region_composer_takes_the_keyboard`）；为了让测试找到输入框，撰写框里放输入框的那一块加了 `debug_selector`「comment-composer-field」。

## 内核 v5 · 审阅铺满的列宽（2026-11-18 作者定的）

kernel-v5 第 15 节第 52 条，作者「全照建议」，`handoff/v5-followups.md` 的 SF 已把审阅铺满的分列接到 `dr-view-review/src/panel.rs` 的 `fill_columns`。铺满宽减 24 再除以 310 取整，限制在 1 到 6 列。同文件测试核对未铺满、换列临界宽度和上限。

## AL 批注里的链接跟着「自动链接」（2026-11-24）

- 批注里 @ 出来的链接记成手动的（`entity_manual`，对外 JSON 里 `manual: true`），不受开关影响；自动的链接在条目自己的「自动链接」关着时读成普通字（`resolve_linked_text`），作者的总开关关着时审阅栏只留手动的（`v3.rs` 的 `load`）。改字时看不见的自动链接照留在数据里，开关再打开就回来。
- 总开关一变，外壳把设置交给书库后调 `dr_view_review::auto_links_changed`，每个审阅栏当场重读（测试 `tests/v3.rs` 的 `the_review_tab_follows_the_authors_setting_at_once`）。
- 规则在 [kernel-v5.md 第 16 节「自动链接」](../kernel-v5.md#自动链接)。

## 2026-12-13：铺满审阅右侧编辑区收敛（r1213-polish2）

- **移除「跳到此处」并统一「查看原文」直跳**（`dr-view-review/src/sheet.rs`）：删除右侧临时编辑区中的 `review-sheet-jump`（Go to source）与可折叠快照抽屉；「查看原文」（`review-sheet-view-original`）与未铺满批注卡一致，点击直接跳转到批注对应的条目或正文位置（有摘录时位于摘录区，无摘录但可跳转的条目/素材/任务批注位于来源上下文区）。
- **字体与操作行统一**：`sheet.rs` 与 `panel.rs` 全面退出 `Role::Index` 改用 `Role::Ui`（页脚时间戳保留 `.tabular_nums()`）；上下文区的「改挂别处 / 取消挂载」改为与「查看原文」同基线、常规字重的 `Role::Ui` 行内操作项（测试 `dr-view-review/tests/review.rs::filled_review_sheet_omits_go_to_source_and_view_original_jumps_for_quoted_and_unquoted`）。

## 2026-12-13：批注内容升级为富文本（方案 B+C，复用 `comments.<id>.body`）

- **零新文档、兼容纯文本存储**（`dr-model/src/rich_text.rs`、`dr-doc/src/v3/linked_text.rs`）：新增 `RichText` 领域模型，直接复用 `book:<id>` 内既有 `comments.<id>.body` `LoroText`（无需独立 `DocId` 或同步协议改动）。带块级样式的批注以携带 `block::ID` 的末尾哨兵 `\n` 存块属性，`linked_text::read_text` 对外自动剥离哨兵 `\n`，`linked_text::update` 与自动链接回填自动保留既有富文本标记与哨兵属性；`CommentInfo.body: LinkedText` 保持不变以兼容 Agent 工具与列表读取。
- **工作区命令与无损撤销**（`dr-workspace/src/dto.rs`、`commands/v3/comment.rs`）：`CommentCreateIn.body` 与 `CommentUpdateIn.body` 升级为 `CommentBodyIn::{Plain, Linked, Rich}`；纯格式修改触发正常提交，且 `comment.restore_body` 扩展可选 `expected_rich` / `body_rich` 实现富文本无损撤销与并发格式冲突检测（回归 `dr-workspace/tests/comment_rich_body.rs`）。
- **全部四处编辑入口与卡片展示**（`dr-view-review/src/{v3.rs, rich_text.rs, sheet.rs, panel.rs, composer.rs}`）：铺满右侧编辑抽屉、未铺满卡片行内编辑、撰写浮窗与顶栏悬浮批注框全部迁移至 `dr_editor::CommentEditor`（支持粗体/斜体/下划线/删除线/行内代码/高亮/链接/引用/三类列表/受限斜杠菜单/选区浮条/`@` 提及），纯格式改动即点亮保存与还原；列表卡与铺满卡片改用 `dr_ui::rich_text` 轻量只读富文本渲染（不挂载多份 `ProseEditor`，保留中文避头尾断行与 `auto_links` 开关过滤，关闭自动链接时编辑保存不会把隐藏自动链接晋升为手动链接）。回归：`dr-view-review/tests/review.rs`、`tests/v3.rs`。

## 2026-12-14：右栏原地纵向展开批注、无锁自动保存与 Entry Prose 样式统一

- **未铺满原地纵向展开、多卡同时展开与全展开/收起**（`dr-view-review/src/{panel.rs, sheet.rs}`）：删去旧的窄卡片行内 `editing` 状态机、横向整栏滑入视图与手动 `review-sheet-save` / `review-sheet-revert` 按钮。未铺满右栏的卡片展开态（`expanded_ids: HashSet<String>`，支持多张卡片同时展开互不折叠）与当前激活的「内容编辑态」（`sheet_id: Option<String>`）彻底解耦：每张批注卡片与清单行右上角均常驻折叠/展开切换按钮（`{id}-card-toggle-{cid}`，展开态同位转为 `ChevronUp` 与 `review-card-collapse`），右栏工具栏「当前」按钮右侧紧邻新增「全部展开 / 全部收起」切换按钮（`review-toggle-all` / `{id}-toggle-all`）。单击卡片切换按钮以只读展开态原地展开（点击展开正文 `review-card-inline-body` 进入无框编辑，光标经 `ProseEditor::place_caret_at_point` 精准落在实际点击的字符处，且不触发列表跳滚）；双击收起态卡片或悬浮菜单「编辑」直接展开并进入内容编辑（光标置于文末）；按 `Esc` 或失焦退出内容编辑态时自动落盘但**不自动收起**卡片切换按钮，仅点击切换按钮、双击头部或点击「全部收起」才收起卡片；点「查看原文」在主工作区跳转原文并保持展开；铺满与收起之间无缝保留草稿并同步切换无框/带框编辑外观。
- **顶部状态筛选默认展示全部并收敛为单个「未解决」开关**（`dr-view-review/src/panel.rs`、`dr-i18n`）：审阅栏顶部移除原先的三段式「未解决 / 已解决 / 全部」切换，默认状态改为 `StatusFilter::All`（同时展示未解决与已解决），左上角仅保留单个「未解决 n」开关按钮（`ScopeToggle`、`review-filter-open`，点按筛选仅看未解决、再点恢复全部），同步清理不再使用的 `v3Review.statusResolved` 文案键。
- **收起态高度上限翻倍、仅收起态可拖拽调高、白底内容卡片与极简时间戳页脚**（`dr-view-review/src/{panel.rs, sheet.rs}`、`dr-editor/src/comment/mod.rs`、`gpui-prose/src/layout/setting.rs`）：未铺满卡片收起态正文最大高度翻倍至 `COLLAPSED_BODY_MAX_H = 128 px`（约 4–5 行 Entry Prose、`overflow_hidden`），摘录按前 60 字截断；底边 `6 px` `cursor_row_resize` 拖拽条仅保留在收起态，拖拽上限精确等于该卡完整正文展开的自然高度（动态采集内层未裁切正文高度与卡片头/摘录高度计算，绝不拖出空白，双击底边恢复默认）。展开态禁止调高、不设高度上限且不嵌套 `scroll_y`（顺带根治展开态内容区拦截外层列表滚轮滚动的问题），完全由内容自然填满。收起态与展开态（只读、编辑、过渡）统一采用 `p.page.solid()` 白底稿纸容器（`rounded(SM)`、`surface::HAIRLINE` 边框、`10×7 px` 内边距）承载正文内容。仅在展开态于原文区与正文区上下插入带留白的细分割线（`review-card-divider-top` / `review-card-divider-mid` / `review-card-divider-bottom`）；展开态页脚（`review-card-footer`）去掉来源词与状态词，只保留创建与上次修改时间并以 `s.micro / s.line_micro` 更小字号展示。未铺满展开卡片移除「删除」与「交给 Agent」（两项统一收归悬停菜单，铺满右侧临时编辑区保留全套按钮），而「改绑目标… / 解除绑定」仅在指针位于该展开卡片内部时显现（`hovered_card`）。
- **展开态悬停菜单规则与「交给 Agent」跨间隙修复**（`dr-view-review/src/panel.rs`、`dr-ui/src/components/hover_card.rs`）：未铺满展开卡片在悬停时依然正常显示悬停菜单（含编辑、解决/重开、改绑/解绑、交给 Agent、删除），仅当该卡处于内容编辑态且指针位于正文编辑区域（`over_editing_body`）时临时抑制悬停菜单，移回卡片头部、原文或页脚即恢复弹出（`HoverCard` 的 `force_open(false)` 同步抑制等待计时器并在解除抑制时若指针仍在目标上自动恢复驻留计时）。修复悬停菜单「交给 Agent ›」向侧边输入框（`review-agent-sub-box`）移动鼠标穿过 `8 px` 间隙时菜单瞬闭的缺陷：跨间隙期间保持 `HoverCard` 锁定与子框挂载（`320 ms` 宽限并订阅输入框失焦，首次测量边界后主动触发重绘，点击输入框 64 px 容器任意位置即聚焦 `TextArea`）。
- **同步纵向展开/收起过渡动画**：采用 265 ms 缓出过渡（`EXPAND_MOTION = Motion::new(motion::PUSH.duration, motion::STRUCTURAL.easing)`），由统一进度 `p ∈ [0, 1]` 同步驱动上部分割线、超长摘录伸展、改绑/解绑行（`review-card-retarget-slot`）、中部分割线、正文高度插值以及下部分割线与时间戳页脚（`review-card-lower-slot`）同时展开与同时收起（不再出现底部先收、改绑行末帧突收的两段跳变），`canvas` 探针实时采集各槽位自然高度并支持展开/收起中途反向无缝续播，`reduce_motion` 下瞬切。
- **批注正文样式对齐 Entry Prose**（`rich_text.rs`、`lib.rs`）：导出 `comment_rich_text` 从 `dr_editor::resolved_prose_style` 读取当前条目的正文字体族、字号、行高与段距，全部审阅卡片、任务行、`CommentEditor` 与素材批注卡彻底统一至 Entry Prose 单一真源，不再维护独立字体表。
- **静默无锁单飞自动保存与并发冲突保护**（`v3.rs`、`panel.rs`、`sheet.rs`、`lib.rs`）：`v3::load` 同步记录每条批注的轻量 `RecordPrecondition`，详情编辑采用 `AUTOSAVE_AFTER = 600 ms` 尾部防抖 + 失焦/`Cmd+Enter`/切批注/收起/`Esc`/解决/改挂/交给 Agent/`settle_for_release` 立即落盘；保存期间绝不禁用 `CommentEditor`，以单飞泵串行续写写盘中追加的输入并在关闭后秒开时无缝接管在途写盘；正常自动保存完全静默，不展示「已保存」或「保存中…」占位行；写后回读 `(RecordPrecondition, base_server_rich)` 精准识别自身自动链接回声以保住本地 `⌘Z` 撤销栈，仅在远端并发冲突或写盘失败时展示错误提示与「重试」，点击悬停菜单或铺满抽屉删除按钮均阻止失焦误触发保存。回归：`dr-view-review`（68 项全绿）、`dr-ui`（`hover_card` 5 项全绿）、`dr-shell/tests/strings.rs`、`dr-shell/tests/v3_release.rs`、`dr-shell/tests/v3_quiet.rs`。

## 2026-12-17：隐藏批注时跳转仍播砂笔动画并在播完后自动隐藏；通读视图内直跳不新开条目页

- **隐藏批注与已解决批注的瞬态跳转动画**（`dr-editor/src/decor/mod.rs`）：无论编辑器底栏「展示批注」（`editor.comment_marks_visible`）开或关，也无论目标批注为未解决或已解决状态，点击批注卡「查看原文」触发 `ReviewFocus::jump` 后，`Layers` 都会定位到锚点并播放 `Emphasis::Drawn` 砂笔描红动画（包括首次新开条目页异步加载锚点完成后自动补跳）。当「展示批注」处于关闭或目标为已解决批注时，仅临时呈现该条批注，待动画（`380 ms + 120 ms × (行数 - 1)`）与短暂停留结束后自动淡出隐藏，且切换开关或隐藏期间保留全部未绘制批注锚点不丢失。回归：`dr-editor/tests/decor.rs::{jumping_to_a_comment_while_marks_hidden_plays_animation_then_hides, jumping_to_a_resolved_comment_plays_transient_animation_then_hides}`。
- **通读视图内原位跳转**（`dr-editor/src/book.rs`、`dr-shell/src/workspace/{review.rs, sidebar.rs}`）：`BookEditor` 新增 `doc_for_entry` 与 `has_comment_anchor`，`Workspace::open_review_target` 在当前标签已是通读视图（`Target::Book` / `BookView` / `BookLane`）且包含该批注对应的正文模块或条目时，不再新开单条目标签页，而是留在通读视图内（若审阅铺满则先退出铺满）直接滚至对应锚点或章节并播放批注动画；目标不在通读视图内（如非成书模块、其他条目或素材）时照常打开目标页。回归：`dr-view-page/tests/mounted.rs::review_view_original_jumps_in_place_inside_read_through_view_and_animates_even_when_hidden`。

## 2026-12-17：卡片的动作能用键盘打开、「按更新时间」排序、别处画审阅卡（r1217 MT）

依据 0.1 对照审计（D.md 1.3、1.4、1.1）。

- **卡片能用键盘打开动作。** 2026-12-17 作者定：照 0.1 的 `ReviewItemCard`（卡是 Tab 停靠点，⇧F10 或菜单键打开来源悬停卡）。
  - 每张卡（批注卡、展开卡、清单行）是 Tab 停靠点（`wrap_card` 上卡自己的焦点句柄，`tab_stop`）。从列表本身按 Tab 进到第一张卡；卡上 Tab、⇧Tab 在卡间走，走到的卡就是选中的卡；键盘在卡上时 ↑↓ 选卡，键盘跟着走。
  - 卡上按 ⇧F10 或菜单键，打开它的悬停卡给键盘（dr-ui 的 `CardKeys`，和 KB 左栏同一套）：键盘进卡，停在第一行。↑↓ 走行，只停在这张卡出现的行（编辑、查看原文、改挂、解除挂载、解决/重开、交给 Agent、打开对话、删除）；Enter 执行那一行，和点它一样（「交给 Agent」不带附言直接交）；Esc 或空格关上，键盘回到那张卡。
  - 行内编辑按 Esc 退出后，键盘回到那张卡（原来回到整个列表）。
  - 回归 `tests/review.rs::shift_f10_opens_a_cards_actions_for_the_keyboard`（Tab、⇧Tab、⇧F10 后的焦点和亮起的行、Esc 回卡、菜单键、键盘解决、键盘编辑并存盘、键盘删除）。
- **「按更新时间」排序。** 2026-12-17 作者定：照 0.1 的第二种排序。
  - 批注本来就记修改时间，不改数据：`comments.<id>.updated_at`（秒），新建时写，改正文、状态、挂处、元数据时都更新（`dr-workspace/src/commands/v3/comment.rs`），`CommentInfo.updated_at` 早已对外。
  - 排序下拉在「最早优先」后面加第四项「按更新时间」（`SortOrder::Updated`，偏好值 `updated`，文案沿用 0.1 的 `leftSidebar.sort.updatedAt`）：最近改过的在前；没有 `updated_at` 的旧批注按创建时间算；同一秒按 id。分组内、平铺和 `v3::Snapshot::listing_sorted` 三处同一规则。
  - 回归 `tests/review.rs::the_updated_sort_puts_the_comment_changed_last_first`（先写后改的排到后写没改的前面，「最新优先」照旧按创建；平铺列表里卡的上下次序也对）。
- **别处画审阅卡。** 素材页右边的批注列换成审阅卡（[M19](m19-materials.md) 同日一节）。接口：
  - 宿主用 `v3_panel::ensure` 取一个自己 id 的审阅视图，在 `ReviewView::host` 里用 `render_card` 画卡，并给出 ↑↓ 走卡的次序；宿主自己选中一条时用 `ReviewView::choose` 让卡亮成选中。`host` 带上展开收起的动画、卡片拖高、改挂和原文两个对话框、按键，和审阅栏 `render` 用的是同一个外框（`frame`）。
  - 宿主关掉时调 `dr_view_review::forget(id)`：正在编辑的字先存，在途的写入落盘以后才从中枢移走这个视图。


## 2026-12-28：发版前的一轮修整

发版前的端到端测试查出来的，编号是那次测试的问题单。

- **「正文已改动」跟着正文变**（RMS-003）。引的那几个字改了，停笔 0.4 秒后卡上就有「正文已改动」，改回去就没有；原来要等书目别处变一次。
- **新建的批注存好才关框**（RMS-016）。没存上时撰写框和字都留着，写明没存上，再按一次「保存」还是同一条，不会存成两条。存好以后右栏能看见它：筛选挡着就放开，折着的组就展开。
- **「当前」只剩一组时不折**（RMS-032）。原来在「全部」里收起过的组，到「当前」里是一片空白。
- **引文的快照小窗拿键盘**（X-edt2-6）。Esc、空格、回车关上它，不再写进正文。
- **正在写的批注被别处删掉**（X-exp2-4）。卡留着，写明这条已被删除，两个按钮：「另存成新的一条」（挂回原处；原处没了挂到那个条目或文件；再没有就不挂）和「不要了」。删除被撤销、那条回来了，就接着自动存。没处理完之前退出或换书库会拦下来，提示用大白话说。
- **没画出来的批注也跳得准**（RMS-009、X-exp2-1）。已解决的、关着「展示批注」的、字已经没了的，都先按现在的正文找到位置再跳；字没了的跳到原处，不画线。
- **只在一处的字上写批注**（EDT-023、EDT-024）。通读视图里跨两章的选区写不了批注，会说一句；斜杠菜单的「批注」写的是光标所在的那一段，没有字的段没有这一项。
- **图集里文件的批注打开那个文件**（RMS-038），见 [M19](m19-materials.md) 遗留第 5 条。
