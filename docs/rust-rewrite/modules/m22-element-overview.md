# M22：要素全景 Super View（`dr-view-element-overview`）

## 内核 v5 T9

岛屿和关系现在是左栏任一个 Tab 的铺满摆法，范围跟随 Tab。每个能收条目的下级可以是一座岛。关系保留图例、小卡、浮岛和拖动固定。下文的全窗入口及整书取范围属于旧版本。

见[栏的铺满](k4-panel-fill.md)。

**2026-12-06 作者定（r1206 L3 做）：** 「左栏铺满的关系删掉吧。现在island里面的表达就够了。」左栏铺满只剩看板和岛屿，`relate.rs` 和「关系」摆法连同它的力导向布局、拖动固定（`relation_graph` 坐标）、「重新排布」一起删掉；本机记着「关系」的 Tab 打开成岛屿（`FillLayout` 的 `relation` 读成 `island`）。关系照旧在岛屿上画成弧线、在小卡上列出，Shift 点两张卡照旧建关系。右栏的关系图（`dr-view-relations` 的 `graph_fill`）不归这里，没动。同一轮：

- 岛屿小卡去掉「只看它」（作者：「群岛的 card 不需要 only this」），状态和文案一起删。
- 页眉右边的「找要素」搜索框只剩输入框自己那一层框，和旁边按钮一样高、同一条中线（以前外面又套了一层 26 px 的框，里面的输入框比它高，看着歪）。测试 `the_find_field_sits_level_with_the_buttons_beside_it`。
- 小卡和浮岛抽屉挡住指针：指着、点、滚轮都不落到下面的画布上。测试 `the_card_has_no_only_this_and_keeps_the_wheel_from_the_canvas`。
- 小卡和抽屉抽成共用的 `dr-view-peek`，左栏铺满的看板点卡片也用它（见下面「共用详情卡」）；右栏「关系」铺满时点图上的名字也用它（同日 R2b，见 [m17](m17-relations.md) 最后一节）。
- **岛名一行和空岛那句话收在岛里**（r1206 FH，作者回「都修」）：岛名一行（记号、名字、个数、×、+）字号不跟缩放走，缩得很远时伸进右边那座岛，两个名字叠在一起；空岛的「还没有要素」折成几行掉出框。现在岛名一行只用本岛这一列（本岛加上后面的空隙，离下一座岛的框线留 3 px，`view/legend.rs`）：放不下时先让 × 和 +，再让个数，再把名字截成省略号，连一个字带省略号都放不下才藏名字、只留记号。空岛那句话只排一行，框装得下才画（两格宽一行高的空岛要缩放约 0.88 以上）。默认缩放 0.9 下名字都是整的；样本书铺满时重置到 0.5 左右，最窄的两格岛（「文本素材」）的 + 让掉了，它原来压在右边「要素」的框线上。回退：`legend::fit` 一律回 `Fit::ALL`、`empty_fits` 一律 `true`。测试 `zoomed_far_out_an_islands_legend_keeps_off_its_neighbours`、`an_empty_islands_line_stays_inside_its_box`（改前都红：0.4 时「地点」的个数压在「Supporting characters」上，空岛那句话 54 高伸出 36 高的框）、`at_the_usual_zoom_an_islands_name_is_whole`，和 `view/legend.rs` 的四条。
- **岛里的分组名让着岛名一行**（r1206 FH 补，协调者看截图提出）：分组名（Characters、Places、Volume I 这种）字号最小 9 px 不再缩，卡片却跟着缩，缩得很远时分组名压在岛名一行上。现在分组名的字（按字身，即站在基线上、字号那么高的方框；不按整行行高，也不按字体留给重音符号的上下沿，那样滚轮中间那档就藏多了）既不碰岛名一行、也不碰本组第一排卡片才画，放不下就藏，岛名一行优先（`legend::group_fits`、`letters`）。缩放约 0.68 以下藏起来；0.9 和滚轮中间那档（约 0.74）照旧。回退：`group_fits` 一律 `true`。测试 `zoomed_far_out_a_group_name_keeps_off_the_legend_and_its_cards`（改前红：0.4 时「Volume I」压在「书稿」那一行上）和 `view/legend.rs` 的 `a_group_name_keeps_off_the_legend_and_its_cards`。

### 共用详情卡（`dr-view-peek`，2026-12-06）

作者：「看板点击卡片在右侧打开详情卡，可以快速编辑，像群岛一样」。岛屿原来自己画的小卡和浮岛抽屉搬进 `next/crates/dr-view-peek`，岛屿和看板各用一份：

- **小卡**（`EntryPeek`，`PeekMode::Peek`）：画布右上角，名字和记号、住在哪、梗概、提及次数、关系（点另一头换过去）、常同段的条目，底部「在标签页中打开」「编辑」。
- **抽屉**（`PeekMode::Sheet`）：「编辑」把小卡长成右侧抽屉，里面挂真正的条目页 `EntryPage`，左边可拖宽，宽度比例记在卡上。头一行是记号、名字和「在标签页中打开」「返回卡片」「关闭」三个按钮：名字放不下就省略号，按钮整组留在抽屉里；不写类目（同日 R2b，协调者照推荐定：下面的条目页就是大字名字、下面一行类目）。抽屉再窄也不小于 `SHEET_MIN_WIDTH`（560）：条目页里照旧是主编辑器的边距和 `SLIP_SHARE`，只按比例时右栏关系图那块窄画布里「基本属性」只剩约 280 宽，「摘要」两三个词一折行。拖边比 560 宽时照旧跟手，往里拖到 560 就停住。抽屉里「字段」（键值）一行按纸片的实际宽度分：先让掉文字栏两边各 40 的空，再让键那一列（140 让到 84，不窄过表里最长的键名），值一行装得下「Rosings Park, Kent」（r1206 FH，原来只剩约 54 宽、一个词一行；见 [k4-g1](k4-g1-pages.md)「键值表的行」）。画布窄到放不下 560 时，560 让位，抽屉左边总给画布留 `SHEET_ROOM_LEFT`（24）、右边 12。排法：抽屉区是一行靠右，560 是抽屉的 flex basis（能缩），比例是 `min_w`（不缩），左右外边距 24 和 12（taffy 里最小宽压得过最大宽，不能靠 `max_w` 封顶）。岛屿把岛挪到抽屉旁边时按 `sheet_width(画布宽)` 算抽屉占多宽，它和画出来的一样。
- **图例让开小卡和抽屉**（同日 R2b，真窗口里发现的）：群岛开着小卡时，右上角的关系图例原来离右边 296，小卡离右边 16、宽 300，图例右边 20 点压在小卡上；开抽屉时原来固定离右边 436，抽屉有了 560 的底以后整块压在抽屉上。改成：小卡时离右边 `CARD_WIDTH + 28`（小卡的 16 加 12 的空），抽屉时离右边 `sheet_width(画布宽) + 24`（抽屉的 12 加 12 的空），跟着抽屉宽窄走。画布窄到抽屉左边只剩 24 时，图例被推出画布左边、裁掉看不见，不另做收起。回退：两个分支换回 `px(296.0)` 和 `px(436.0)`。测试 `the_legend_stands_beside_the_card_and_the_sheet`（小卡和抽屉各一次，图例右边不过它们的左边；改前图例右边在 1616、小卡左边在 1596，红）。
- 两层都 `occlude()`：指针、点击、滚轮停在卡上。

**2026-12-09（r1209 UI 打磨）：**

- **点击节点直开右侧编辑抽屉**：在左栏铺满（白板、群岛）与右栏铺满关系图统一启用 `EntryPeek` 直开模式（`direct_sheet = true`）：单击节点、岛头或岛内子层级分组头（`IslandGroupLayout::group_level_id`）直接展开右侧 `EntryPage` 临时编辑抽屉，跳过中间小卡。抽屉只和画布并排（2026-12-23，见 [F5](../foundations/f5-ui.md) 的「共享令牌与抽屉底座」；r1209 的「并排 / 浮动」按钮去掉），画布让出宽度，图例跟着画布的右边走；岛屿不动，只有点的那张卡或那座岛被切到时才移进来（`keep_in_canvas`），关掉抽屉时挪回来，中途自己拖过、缩放过就不挪（`put_back`）。
- **群岛同段连线阈值改为手动输入**：`OverviewHeadEnd` 去掉预设档位循环按钮（`1 → 2 → 3 → 5`），改为可手动输入正整数的输入框（`se-threshold-input`，即时生效并在回车/失焦时规范化）。

画布怎么接：

1. 建一份：`cx.new(|cx| EntryPeek::new(Some(page_host), cx))`；书换了调 `set_host`。
2. 订阅 `PeekEvent`：`Pick(id)` 是在卡上点了另一个条目，由画布决定打开什么；`Mode` 是长成抽屉或收回小卡；`Closed` 是点了 ×；`Resized` 是拖了宽度。
3. 点条目时自己准备 `Facts`：画布手里有的就自己拼（岛屿用它已经算好的共现和归属），没有的用 `Facts::of(&book, id, &Graph::load(lib, book_id), &present)`；然后 `show(facts)`（`show_sheet` 直接开抽屉）。书变了用 `update_facts` 换内容，卡开在哪不变。
4. 画的时候把它当作画布 `relative` 容器的最后一个子元素：`.child(peek.clone())`。
5. Esc 接到画布自己的「收一层」上：`dismiss_one_layer()` 先把抽屉收回小卡，再关小卡，返回有没有收掉东西；都没有才轮到退出铺满。
6. 要多加按钮用 `set_actions(Vec<PeekAction>)`，排在「在标签页中打开」前面。
7. 画布自己画了这个对象的小卡（岛屿点岛头）时，`Facts.card = false`，只借抽屉。

2026-12-24 起 Agent 铺满时右边打开的条目也用它（`dr-view-agent/src/panel/dock.rs`，直接开抽屉）；要停在某个模块或某几段用 `show_sheet_at(facts, module, lines)`，`set_width_ratio` 让抽屉照画布记着的宽度打开。

现在接了两处：岛屿（`dr-view-element-overview/src/view.rs`、`view/island.rs`）和左栏铺满的看板（`dr-view-elements/src/panel/v3/peek.rs`，只在左栏铺满的看板上建；单击开、再点同一张关、点空白不关、双击照旧开标签页、拖动不算点击，Esc 走 `Rendered::on_close_panel`）。`dr_view_peek::init` 让每张卡在换库前放掉它的条目页。测试：`dr-view-element-overview/tests/element_overview.rs`、`dr-view-elements/tests/left_layouts.rs` 的 `a_board_card_opens_the_shared_detail_card_as_on_the_islands`。

**2026-11-17，RD。** 关系图把每行展开为左右条目对，按定义和方向去重。显式边用墨色，边和图例显示关系名字，并保留关系显隐与「正文同段」。旧的类型管理、建边和边详情入口已移除。（2026-12-06：关系摆法删掉后，这一段讲的是群岛里展开的关系行；RL 接回建边的地方改在正文、悬停卡和右栏关系卡，不在这张画布上。）参见 [RD 交回](../kernel-v5.md#rd-交回项目关系与带链接的短文字2026-11-17)。

这张画布（原 `SuperView::Elements`「要素全景」，11-16 起是 Tab 铺满）上曾有**「关系」**与**「群岛」**两种布局；2026-12-06 作者定「左栏铺满的关系删掉吧。现在 island 里面的表达就够了」，力导向的关系画布（`relate.rs`）和它记在 `EntryLayout::relation_graph` 的坐标一起删掉，只剩群岛。群岛直接建立在 canonical v3 书目模型（`Entry`、层级 `LevelSettings`、多归属 `Membership`、显式 `Relation` / `RelationType` 与真实段落引用索引）之上。已按规范移除旧版扁平章节出现带，不引入任何书序轴或幕假设。

## 结构与职责划分

- **`next/crates/dr-workspace/src/cooccurrence.rs`（v3 同段共现与提及查询）**
  - `Workspace::entry_cooccurrences(book)` 先通过 `flush_book_prose_indices` 刷入当前书打开中或待更新的 `body:<entry>/<module>` 正文派生索引，再读取 `Library::entry_module_references_in_book`。它只在被调用的那一刻是新的；群岛之后怎么跟上见下文「同段和提及跟着正文走」。
  - 仅统计源条目与目标条目均存活（未进回收站）且 `target_kind == "entry"` 的 `Link | Mention` 引用：引用次数计入目标条目的总提及数；当两个不同存活条目在同一 `(source_doc, source_block)` 非空段落块内同时出现时，记一次真实同段共现；`source_block == None` 的记录只计提及次数，绝不拼凑伪同段。
- **`next/crates/dr-view-relations/src/legend.rs`（共享关系图例）**
  - 提供无状态共享组件 `Legend` / `Row` / `render`，在内容区右上角统一绘制「正文同段」砂线开关、各 `RelationType` 颜色图例与计数显隐开关、「编辑类型」与「新建手动关联」入口，供全景视图复用。
- **`next/crates/dr-view-element-overview`（M22 舞台）**
  - **确定性「群岛」分箱布局（`isles.rs`）**：从 canonical v3 读取 Tab 里开着「层级」或「收别处的条目」的条目当岛屿（2026-11-24 核对：不看 `auto_link`），区分本层常住条目（`residents`）、子层级分组与 `accept == true` 收入的归属成员（`members`），多归属要素按 `(island_id, group_idx, entry_id)` 各自赋予交互标识（2026-12-06 去掉关系摆法那一路的去重）。双带货架装箱（`Top` / `Bottom`）平衡总宽；画布支持远／中／近三档缩放 LOD，印章尺寸随提及次数对数权重缩放。
  - **页眉双槽与按书本机记忆（`view.rs`）**：`head_start` 槽右侧显示 `{{categories}} 类 · {{elements}} 要素`；`head_end` 槽提供要素搜索定位（一个小号输入框，和旁边的按钮对齐）、同段连线阈值（`≥1 / ≥2 / ≥3 / ≥5`）与画布重置（2026-12-06：摆法切换器在 Tab 头上，只有「白板 | 群岛」；「重新排布」随关系摆法一起删）。`Workspace::book_memory("element-overview")` 按书把连线阈值、隐藏关系类型和浮岛抽屉宽度比例存进 `local_state`（`memory.rs`；关系坐标不再存，老的存着也不读）。
  - **守卫写入与 G1 / G2 复用（`view.rs`、`view/island.rs`、`view/relations.rs`）**：
    - 在「群岛」画布把要素拖到另一座岛：直接复用 G2 的 `dr_view_elements::data::v3::{drop_target, prepare_drop}`——目标层级 `accept == true` 时添加 `Membership`，`accept == false` 时移动常住父层级 `Entry.parent`，并完整接入工作区 `undo`。
    - 按住岛名拖，这座岛跟着指针走几格就停在几格以外，别的岛和画布都不动；按住一个要素拖也不带动画布，放得到别的岛上（2027-01-01 改：原来按下的同时也在平移画布，岛放下来总在原处附近）。按住水面拖照旧平移。
    - 拖走一座岛、一座岛长大，别的岛都留在原处，只有被它盖住的那些才另找地方（2027-01-01；原来没碰过的岛也跟着换排）。各岛站在哪记在本机，和拖过的岛记在一起；一座都没拖过的，照旧每次重新排。
    - 关系增删与类型管理：支持 `Shift + 点击` 两要素（或从浮岛小卡点「从此要素新建关联」）弹出建边面板，点击关系边弹出详情／删除气泡，以及关系类型增删面板（走 `relation.create`、`relation.delete`、`entry_relation_type.put`、`entry_relation_type.delete`）。
    - 浮岛小卡与内嵌 G1 编辑器：点击要素或岛头在右上角打开 Peek 小卡（展示提及次数、所属类目、前 5 名常同段同伴、双向关系列表、「在标签页中打开」与「编辑」；2026-12-06 去掉「只看它」，小卡和抽屉搬进 `dr-view-peek`）；点「编辑」原地展开可拖宽的右侧浮岛抽屉并直接挂载 G1 的 `dr_view_page::EntryPage`，不复制第二套字段或正文编辑器。

## 生命周期与释放屏障

- 注册 `dr_shell::release` 释放钩子：`before_release` 同步置位冻结门（拦截拖动固定、跨岛拖放、建边与展开编辑器），卸载内嵌 `EntryPage`、取消过渡动画并释放 `Workspace` 引用，确保换库或退出时 `try_shutdown` 零泄漏通过；`after_release` 从当前 `Services` 重新绑定并恢复交互。

- **只在显示时跟着书变（2026-11-13）**：全景经 `dr_shell::pages::follow_super_view` 跟工作区。以前舞台关掉以后，每次书目变动它仍在主线程整份重读（岛屿、布局、关系、全书共现查询）；现在关着时什么都不读，再显示时一次补齐。切到另一本书时，给上一本书留着的全景不再跟过去，新书的全景由舞台另做。测试 `a_closed_overview_does_not_follow_the_book_and_catches_up_when_shown`。
- **同段和提及跟着正文走（r1206 IX，2026-12-07）**：FH 那一路报：新 profile 写完样书马上开群岛，图例「正文同段」的数有时 221、有时 239，之后也不变。原因是群岛只在打开、换书、书目变了的时候读一次 `entry_cooccurrences`（它读之前会把这本书落后的正文当场补上，所以读的那一刻是对的）；正文变了书目不变（Agent 改了一段、打开「自动链接」后把名字一篇篇补上链接、样书正文还没写完就开了群岛），群岛就一直拿着打开那一刻的数。发布版上 221 没复现出来（全新 profile 写完样书后约 5 秒开群岛，改前改后、重开都是 239）；对得上的解释是 FH 开群岛时样书正文还没写完，读到的是写完的那部分。真窗口另量了一次（改前改后各一遍）：群岛开着时用命令把一段同时提到几对人物的正文改掉，按索引算该从 239 变成 230——改前 6 秒后仍是 239、重开 App 才是 230；改后 1 秒内变成 230。现在群岛听 dr-store 的索引事件（正文的 `index`，和一轮补完时的 `index_caught_up`，见 dr-text-index「库开着时补的索引谁会知道」）：一阵事件停 300 ms 后在后台线程读一次，数变了才重算线和小卡（`view/index_watch.rs`）；不在屏幕上（左栏没铺满、换到看板）只记下「落后了」，露出来再读；换库时随库一起放手。测试 `the_islands_read_their_counts_again_when_the_index_moves`：清空一段提到条目的正文，书快照不动，群岛的数自己变、等于重新读的；去掉监听这项就失败。

## `showcase` 样书实拍（《慢钟》）

| 模式 | 浅色（Light） | 深色（Dark） |
| --- | --- | --- |
| 群岛（分类装箱 + 砂线与关系弧） | ![群岛浅色](m22/isles-light.png) | ![群岛深色](m22/isles-dark.png) |

## 验证与 `Preset::Heavy` 参考耗时

- **单元与 GPUI 契约测试**：
  - `dr-workspace::cooccurrence::tests`：验证真实同段共现计数、同篇跨段不误连、`source_block == None` 仅计提及不拼伪同段、以及回收站条目即时排除。
  - `dr-view-element-overview`（6 项纯算法测试 + 5 项 GPUI 集成测试）：验证 `book_memory` 的阈值恢复与双书隔离、跨岛拖放复用 G2 `prepare_drop`（`accept: true` 归属与 `accept: false` 迁居）及撤销、`Shift` 建边与图例过滤及删除、小卡展开挂载 G1 `EntryPage` 及 `library::replace` 释放屏障（2026-12-06：力导向坐标、`relation_graph` 固定解固、邻域隔离三组随关系摆法一起删；新增找要素输入框对齐、小卡无「只看它」且吃掉滚轮两条；R2b 加图例让开小卡和抽屉一条）。
- **调试桥副屏真窗口验收**：在 `showcase` 种子《慢钟》上走通 68 步零挂起场景（点选《慢钟》人物弹出小卡、展开内嵌 `EntryPage` 抽屉再收起、浅深色重开验证 `book_memory` 恢复、真鼠标把要素拖入另一座岛并校验落盘 `parent`）。2026-12-06 去掉其中「关系」摆法的那几步（默认打开关系、拖动固定、恢复自动排布）。
- **`Preset::Heavy` release 空闲实测与优化对比**（约 165 万字符、300 要素、28,468 处实体链接、12,187 对真实同段共现；`cargo test --release --locked -p dr-view-element-overview --test element_overview heavy_seed_reference_timings -- --ignored --nocapture`，机器空闲 `load1m < 4.0`）：
  - **不改格式与行为的热路径优化**：`dr-workspace::cooccurrence` 改用稠密存活条目 `u32` 下标与打包 `u64` 键去重计数；`relate.rs` 复用空间哈希网格桶消除 240 步 × 300 节点的每步 `HashMap<_, Vec<_>>` 分配（该文件 2026-12-06 已删）；`dr-doc::v3` 的 `relations_raw` 改为标量字段遍历；`OverviewView` 消除建窗期的重复初次加载与拖动固定后的重复收敛，并对「正文同段」砂线与关系弧启用视口裁剪及分档透明度合并 `PathBuilder::stroke` 批绘（同时 `dr-ui::glass::paint_rim` 对滚出遮罩的玻璃框提前裁剪）。
  - **开书进入首帧（`open_first_frame_ms`，含同段共现查询、300 节点 / 12,187 对弹簧 240 步冷算落定与首帧绘制）**：优化前（`load1m 3.47 → 3.31`）`160.47 ms` → 优化后（`load1m 3.22–3.64`）**`87.30–91.62 ms`**（满足 `benchmarks.md` Super View 首开 `≤ 100 ms` 发布档预算；视图挂载至首帧 `first_frame_ms` 由 `99.29 ms` 降至 **`73.48–76.80 ms`**）。
  - **单帧绘制（30 帧）**：优化前 `p50 = 12.24 ms`、`p95 = 14.60 ms` → 优化后 **`p50 = 8.93–9.35 ms`、`p95 = 9.46–11.22 ms`**（满足 60 Hz `≤ 16.7 ms` 与 Super View 最差帧 `≤ 100 ms`）。
  - **拖动固定后重热落定并持久化（`pin_reheat_settle_ms`）**：优化前 `372.02 ms` → 优化后 **`252.32–261.44 ms`**。
  - **铺满左栏的「岛屿」拖动和缩放（r1206 P，2026-12-06）**：作者说铺满的左栏卡。量出来重型书上拖一下岛屿一帧 56 ms，八成在每座岛的「+」上：`data::v3::creation` 每次把整本书的条目和模板序列化再反序列化一遍，看这一层能不能新建，十六座岛每帧十六遍。现在按书的快照记住每个层级的答案（`ElementOverview::can_create_in`，浮岛小卡同用）。画布外整个看不见的岛、岛里看不见的卡也不再搭（`CULL_ROOM`，画布第一帧之前照旧全搭）。岛之间的线（「正文同段」和关系弧）每帧都要重新描一遍：原来交给 `PathBuilder::stroke`，走 lyon 通用的描边（任意路径、拐角、线头）再一个个三角形拼进 GPUI 的路径，重型书上拖动一帧 2 ms、缩放一帧 6 ms。这些线总是一段弯得很缓的二次曲线、平头，现在由 `view/strokes.rs` 的 `Strokes` 按 lyon 默认的容差（0.1 px）把曲线切成直段，每段沿曲线的法线两边各让出半个线宽，铺两个三角形；画出来和 lyon 的差在容差之内（测试 `a_curve_covers_what_lyon_strokes` 拿 lyon 的结果比外框和面积）。数字见 [benchmarks.md](../benchmarks.md)「设置页与铺满左栏的滑动帧时间」。
  - **接着压岛屿的每一帧（r1206 P2，2026-12-06）**：作者要铺满的左栏 120 帧以上。都只改怎么算、怎么搭，画出来一样：
    - 「正文同段」的线在世界坐标里的起点、控制点、终点和深浅档按卡片位置算好记住（`sand_curves`），卡片挪了（`centers_generation`）或线换了才重算；关系弧同样记住（`relation_curves`，关系、隐藏的关系种类、画布上的条目、卡片位置、墨色任一变了就重算：`relations_generation`、`centers_generation`），原来每帧每条关系查十来次表、复制四个字符串。测试 `islands_expand_a_relation_row_to_one_curve_per_pair` 加了：藏起一种关系，画的弧跟着没了，再显示又回来。
    - `Strokes::with_room` 先数好一条线要切几段、一次留够顶点，不再边切边扩。切出来的拐点和 P 那一版逐位相同（测试 `the_corners_are_bit_for_bit_those_r1206_p_cut`）。关系弧试过把同色同宽、前后相连的几条并成一条路径，截图在弧线交叉处差了几级灰（最多 14/255），省下的不到一帧的百分之一，没留，仍是一条弧一条路径。
    - 每座岛的卡片放进一个绘制层（`view/layer.rs`）：GPUI 给层外每个方块、每个字形排先后时，要在之前画过的东西里找压在它下面最高的那个；铺满左栏的重型书上，这一找光卡片的框就占绘制的三分之一。层里的东西一律用层的位置，只找一次。变的只是互不重叠的东西之间的先后：卡片彼此不重叠，一张卡里框先画、记号和名字后画，和原来一样；岛的框、岛名、组名（缩到最小时会碰到卡）都先画，层排在它们上面，跟原来每张卡的框排在它们上面一样。测试 `cards_in_their_layer_sit_where_they_did` 守着卡片的位置大小不变。截图逐像素比过：卡片和字一样；整幅岛屿里有十几个像素差了最多 8/255（重置后的视图 13 个，缩放的半途 21 个），都在一大束线交叉的地方。原因是卡片的先后变了以后，GPUI 把线分批交给 GPU 的分法跟着变了，同一批的线先在一张中间图上叠好再贴上去，叠的次序和舍入不同；单把这一层拿掉、别的都留着，截图和改前一个像素都不差。
    - 没有梗概的卡（远看、中看，近看里没梗概的）脸上少一层盒子：原来一列居中一行（记号、名字），现在一个盒子里一行居中（`row_face`）。测试 `a_card_holds_its_mark_and_name_where_the_column_did` 在六种卡高、四种记号大小、三种名字字号和没有名字时比新旧两种的记号和名字的位置大小，一像素不差。
    - 卡上名字的字号按半像素一档取（`card_name_size`：`11.5 × 缩放`，夹在 10–14，再取最近的半像素）。原来缩放每一下都是一个没排过的字号，名字看得见时每一帧把屏上所有名字重新排字、重画字形；现在字号隔一两下才换一档，换回来的档也排过。和原来的字号最多差四分之一像素：缩放停在两档之间时名字的笔画边缘挪了不到一个像素，并排看分不出（截图比过，见 benchmarks.md 同一节）。这是这一路唯一有意改了像素的地方。测试 `a_name_is_sized_in_half_pixel_steps`（先确认过原来的算法会让它失败）。
    - 数字见 [benchmarks.md](../benchmarks.md)「铺满左栏的岛屿和看板，再压一截（r1206 P2）」。
    - **2026-12-25 随 GPUI `0.3.0` 改写了描线。** GPUI 不再收三角形：路径由 `PathBuilder` 写轮廓，GPU 直接按轮廓填，中间图也没有了（上面「同一批的线先在一张中间图上叠好」那一段只对 `v1.29.3` 成立）。`Strokes` 换成 `view/strokes.rs` 的 `stroked`：一条线的两边各写一条二次曲线（转弯超过 0.5 弧度才切成几段），围起来填满，不走 GPUI 通用的描边。GPUI 现在对一条路径里重叠的地方只算一次，所以每条线各成一条路径，交叉处照旧叠深。测试 `both_sides_keep_half_the_width_from_the_line`、`a_gentle_line_is_one_piece`、`a_line_draws_unless_it_has_no_length`。
      GPUI 每帧把一条路径先分进格子再交给 GPU，格子铺满整条路径的外框，看不见的部分也算，所以线先裁到画布露出来的那一截再写轮廓（`within`，测试 `a_line_is_cut_to_its_part_in_sight`；裁前裁后六张截图最多差 2/255，比同一个构建连截两次的差还小）。
      发布构建、重型书、铺满左栏的岛屿，每帧 CPU 绘制的中位和 p95（三个构建轮着各量三遍，关掉 App Nap；机器同时在编别的分支，`load1m` 80–106）：拖动从 `v1.29.3` 的 7.9–8.5／9.6–9.8 ms 到不裁时的 11.3–12.0／13.1–13.6 ms，裁了以后 8.9–9.6／10.5–11.7 ms；缩放从 5.9–6.5／9.1–9.3 ms 到 12.8–13.2／16.3–17.0 ms，裁了以后 8.7–9.3／11.0–11.6 ms。缩放仍比旧版慢约 2.8 ms，几乎全在 GPUI 给每条线分格子上（取样：画线的 848 次里占 750 次），我们这边省不掉；GPU 那边省下的中间图没有量。把所有线放进一个绘制层试过，差别在噪声里，没留。
  - *附注*：早先在宿主机高负载（`load1m ≈ 10.6–12.0`）下测得的参考值为首帧 `387.78 ms`、单帧 `p50 = 27.28 ms` / `p95 = 45.27 ms`、重热持久化 `876.98 ms`，现已被上述空闲实测正式替代。

## 待协调／待作者

- 旧版扁平「章节出现带」已按规范移除；在 canonical v3 任意深度文稿树下，要素浮岛小卡是否需要新增可选的文稿树提及分布摘要，已记入 [progress.md 的「等作者的事」](../progress.md#等作者的事)（作者 2026-11-11 定：暂缓，并入视觉打磨），本模块不自行设计替代条带。

## 内核 v4 收尾（2026-11-13）

群岛和关系两种视图按条目的模板认「出卡片还是当分组」，不按「层级」开关（`kernel-v4.md` 第 2 节）：模板 `linkable` 开着（装内容的，没有模板的也算）的条目总是一张卡片；开着开关的内容条目（比如给阿Q下面挂了条目）照旧出卡片，住在它下面的条目在同一座岛里成一组，组名是它的名字。只有整理用的模板（分类、分组等）当岛屿或组。判断在外壳的 `BookV3::is_content`。永久测试 `tests/isles.rs`。关系类型的名字经 `dr_view_relations::type_name` 显示：内置的通用关联用界面语言（0.1 的 `relationTypes.genericAssociation.name`），不再显示英文原名。


## 内核 v5：画布坐标那篇小文档（2026-11-15，DX 修补）

看板、网格、关系图的坐标在 `layout:<书>` 里（`kernel-v5.md` 第 8 节）。数据层这几处修了，界面不变：

- 清空一块画布（`layout.clear` 不带条目）逐个删坐标，不再删掉整块画布的键：另一台设备同时拖上去的卡片，合并后还在（`dr-doc/src/side.rs` 的 `clearing_a_canvas_keeps_another_devices_concurrent_drag`）。
- `layout.put` 只收活着的条目，在最近删除里的、书里没有的都拒绝，什么都不写。
- 写坐标时不回收别的条目的坐标（监管会话 2026-11-15 改）：坐标和书是两篇文档、分开同步，别的设备新建的条目，坐标可能比条目先到，按「书里找不到」去删会误删。回收用的 `LayoutTxn::forget_entries`（条目自己在各块画布上的坐标、以它为范围的画布 `<条目>/<摆法>`；范围 `root` 不是条目）留给清除条目的那一步调用，现在没有命令清除单个条目。
- `dr-store` 的 `KNOWN_DOC_KINDS` 加上 `layout`。
- 测试：`dr-workspace/tests/layout_doc.rs` 三条（其中 `a_write_keeps_the_coordinates_of_an_entry_the_book_does_not_have`）、`dr-doc/src/side.rs` 的 `forgetting_entries_drops_their_coordinates_and_their_own_canvases`。

## 内核 v5 · 关系摆法图上的名字（2026-11-18 作者定的；摆法已于 2026-12-06 删，以下是历史）

kernel-v5 第 15 节第 51、53 条，作者「全照建议」，由 `handoff/v5-followups.md` 的 RL2 做：线上的关系名字放不下（压到已经画了的名字或卡上）的先不画，指到那条线上、或点了它连着的卡才出；先画点中那张卡连着的和指着的那条。原来缩放够大、线不多于 60 条时全画，叠着就叠着。Shift 点两头后的名字框里回车就是「建立」。照现在的：图上点线删不掉，删关系去右栏的关系卡。

RL2 在画布上用卡片和已放标签的实际显示框检查碰撞。先放指针命中的曲线名称，再放点中的卡或已选曲线的名称，余下的按线的顺序放。被挤掉的名字让出位置，曲线和箭头仍在。在已有「建立」按钮和输入法组字处理上接回车。

回归在 `dr-view-element-overview/src/view/relations.rs`（标签相撞、指针命中、卡片避让）和 `tests/element_overview.rs`（Shift 选两头、回车建立、按钮和失败留稿）。

## r1217 SH：「聚焦」（2026-12-17）

0.1 要素全景的「聚焦」补回来：画布头上阈值那一格右边多一个开关「聚焦」（`se-focus-control`）。开着时只画两头的卡都在视口里的线（同现的砂笔线和关系线一样），一头在视口外的线不画；拖动、缩放后照新的视口重算（`ElementOverview::in_sight`）。关着照旧全画。开关记在这块画布的记忆里（`OverviewMemory.focus`），下次打开还是这样。0.1 的「只看它」这次不做。测试：`tests/element_overview.rs` 的 `focus_draws_only_the_lines_between_cards_in_sight`（两张卡之间连一条关系，开聚焦、两张都在视口里时画、凑近其中一张让另一张出了视口就不画、关掉又画）。

