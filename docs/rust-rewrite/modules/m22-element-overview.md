# M22：要素全景 Super View（`dr-view-element-overview`）

## 内核 v5 T9

岛屿和关系现在是左栏任一个 Tab 的铺满摆法，范围跟随 Tab。每个能收条目的下级可以是一座岛。关系保留图例、小卡、浮岛和拖动固定。下文的全窗入口及整书取范围属于旧版本。

见[栏的铺满](k4-panel-fill.md)。

**2026-11-17，RD。** 关系图把每行展开为左右条目对，按定义和方向去重。显式边用墨色，边和图例显示关系名字，并保留关系显隐与「正文同段」。旧的类型管理、建边和边详情入口已移除。RL 将在铺满的关系摆法中接回建边，并在右栏加入关系卡。参见 [RD 交回](../kernel-v5.md#rd-交回项目关系与带链接的短文字2026-11-17)。

`SuperView::Elements`（工作台快捷键 `⌘⌥4` / 切页器「要素全景」）在同一张全窗口画布上提供**「关系」**（默认）与**「群岛」**两种布局，直接建立在 canonical v3 书目模型（`Entry`、层级 `LevelSettings`、多归属 `Membership`、显式 `Relation` / `RelationType`、`EntryLayout::relation_graph` 与真实段落引用索引）之上。已按规范移除旧版扁平章节出现带，不引入任何书序轴或幕假设。

## 结构与职责划分

- **`next/crates/dr-workspace/src/cooccurrence.rs`（v3 同段共现与提及查询）**
  - `Workspace::entry_cooccurrences(book)` 先通过 `flush_book_prose_indices` 刷入当前书打开中或待更新的 `body:<entry>/<module>` 正文派生索引，再读取 `Library::entry_module_references_in_book`。
  - 仅统计源条目与目标条目均存活（未进回收站）且 `target_kind == "entry"` 的 `Link | Mention` 引用：引用次数计入目标条目的总提及数；当两个不同存活条目在同一 `(source_doc, source_block)` 非空段落块内同时出现时，记一次真实同段共现；`source_block == None` 的记录只计提及次数，绝不拼凑伪同段。
- **`next/crates/dr-view-relations/src/legend.rs`（共享关系图例）**
  - 提供无状态共享组件 `Legend` / `Row` / `render`，在内容区右上角统一绘制「正文同段」砂线开关、各 `RelationType` 颜色图例与计数显隐开关、「编辑类型」与「新建手动关联」入口，供全景视图复用。
- **`next/crates/dr-view-element-overview`（M22 舞台）**
  - **确定性力导向「关系」布局（`relate.rs`）**：纯 Rust 实现，固定步数（首算 240 步，拖动固定重热 `alpha = 0.35`），初始扰动由 `EntryId` 的 FNV-1a 哈希驱动 `splitmix64`，保证同一本书每次冷算坐标逐位一致。合力包含四项：显式 `Relation` 弹簧、同段共现弱弹簧、按窗口宽高比缩放的所属岛位弱锚点、以及带文字宽度的矩形防重叠分离与斥力。弧线采用二次贝塞尔曲线，有向关系在两端绘制 `source_role` / `target_role` 角标，对称关系在中点绘制类型名；当可见关系边超过 60 条或缩放到远景时，自动收敛角标与远景姓名（仅保留提及最多的前 12 个要素、当前聚焦要素及其一跳邻居）。
  - **确定性「群岛」分箱布局（`isles.rs`）**：从 canonical v3 读取 Tab 里开着「层级」或「收别处的条目」的条目当岛屿（2026-11-24 核对：不看 `auto_link`），区分本层常住条目（`residents`）、子层级分组与 `accept == true` 收入的归属成员（`members`），对多归属要素在「关系」模式下去重并在「群岛」模式下按 `(island_id, group_idx, entry_id)` 独立赋予交互标识。双带货架装箱（`Top` / `Bottom`）平衡总宽；画布支持远／中／近三档缩放 LOD，印章尺寸随提及次数对数权重缩放。
  - **页眉双槽与按书本机记忆（`view.rs`）**：`head_start` 槽左侧放置「群岛 / 关系」分段切换器，右侧显示 `{{categories}} 类 · {{elements}} 要素`；`head_end` 槽提供要素搜索定位、同段连线阈值（`≥1 / ≥2 / ≥3 / ≥5`）、「重新排布」与画布重置。`Workspace::book_memory("element-overview")` 按书将当前模式、连线阈值、隐藏关系类型、浮岛抽屉宽度比例及带弹簧拓扑签名的落定坐标存入 `local_state`：新书默认打开「关系」，上次停在「群岛」的书重开仍回到「群岛」；拓扑未变时重开走 `520 ms` 平滑过渡到上次位置。
  - **守卫写入与 G1 / G2 复用（`view.rs`、`view/island.rs`、`view/relations.rs`）**：
    - 在「关系」画布拖动要素卡片松手即固定：通过 `dr_view_elements::data::v3::prepare_edit` 写入 `Entry.layout.relation_graph`，原样保留同一条目的 `EntryLayout::board` 与 `EntryLayout::grid`；浮岛小卡点「恢复自动排布」即清除 `relation_graph`。
    - 在「群岛」画布把要素拖到另一座岛：直接复用 G2 的 `dr_view_elements::data::v3::{drop_target, prepare_drop}`——目标层级 `accept == true` 时添加 `Membership`，`accept == false` 时移动常住父层级 `Entry.parent`，并完整接入工作区 `undo`。
    - 关系增删与类型管理：支持 `Shift + 点击` 两要素（或从浮岛小卡点「从此要素新建关联」）弹出建边面板，点击关系边弹出详情／删除气泡，以及关系类型增删面板（走 `relation.create`、`relation.delete`、`entry_relation_type.put`、`entry_relation_type.delete`）。
    - 浮岛小卡与内嵌 G1 编辑器：点击要素或岛头在右上角打开 Peek 小卡（展示提及次数、所属类目、前 5 名常同段同伴、双向关系列表、「只看它」邻域隔离、「在标签页中打开」与「编辑」）；点「编辑」原地展开可拖宽的右侧浮岛抽屉并直接挂载 G1 的 `dr_view_page::EntryPage`，不复制第二套字段或正文编辑器。

## 生命周期与释放屏障

- 注册 `dr_shell::release` 释放钩子：`before_release` 同步置位冻结门（拦截拖动固定、跨岛拖放、建边与展开编辑器），卸载内嵌 `EntryPage`、取消过渡动画并释放 `Workspace` 引用，确保换库或退出时 `try_shutdown` 零泄漏通过；`after_release` 从当前 `Services` 重新绑定并恢复交互。

- **只在显示时跟着书变（2026-11-13）**：全景经 `dr_shell::pages::follow_super_view` 跟工作区。以前舞台关掉以后，每次书目变动它仍在主线程整份重读（岛屿、布局、关系、全书共现查询）；现在关着时什么都不读，再显示时一次补齐。切到另一本书时，给上一本书留着的全景不再跟过去，新书的全景由舞台另做。测试 `a_closed_overview_does_not_follow_the_book_and_catches_up_when_shown`。

## `showcase` 样书实拍（《慢钟》）

| 模式 | 浅色（Light） | 深色（Dark） |
| --- | --- | --- |
| 关系（默认布局 + 浮岛小卡） | ![关系浅色](m22/relate-light.png) | ![关系深色](m22/relate-dark.png) |
| 群岛（分类装箱 + 砂线与关系弧） | ![群岛浅色](m22/isles-light.png) | ![群岛深色](m22/isles-dark.png) |

## 验证与 `Preset::Heavy` 参考耗时

- **单元与 GPUI 契约测试**：
  - `dr-workspace::cooccurrence::tests`：验证真实同段共现计数、同篇跨段不误连、`source_block == None` 仅计提及不拼伪同段、以及回收站条目即时排除。
  - `dr-view-element-overview`（6 项纯算法测试 + 5 项 GPUI 集成测试）：验证跨库同种子力导向坐标逐位一致、`book_memory` 模式与坐标恢复及双书隔离、跨岛拖放复用 G2 `prepare_drop`（`accept: true` 归属与 `accept: false` 迁居）及撤销、`relation_graph` 固定／解固保留 `board` 与 `grid`、`Shift` 建边与图例过滤及删除、浮岛小卡邻域隔离与展开挂载 G1 `EntryPage` 及 `library::replace` 释放屏障。
- **调试桥副屏真窗口验收**：在 `showcase` 种子《慢钟》上走通 68 步零挂起场景（默认「关系」打开、点选《慢钟》人物弹出小卡、展开内嵌 `EntryPage` 抽屉再收起、切「群岛」、浅深色重开验证 `book_memory` 恢复、在「关系」画布真鼠标拖动固定并出现「恢复自动排布」、在「群岛」画布真鼠标把要素拖入另一座岛并校验落盘 `parent`）。
- **`Preset::Heavy` release 空闲实测与优化对比**（约 165 万字符、300 要素、28,468 处实体链接、12,187 对真实同段共现；`cargo test --release --locked -p dr-view-element-overview --test element_overview heavy_seed_reference_timings -- --ignored --nocapture`，机器空闲 `load1m < 4.0`）：
  - **不改格式与行为的热路径优化**：`dr-workspace::cooccurrence` 改用稠密存活条目 `u32` 下标与打包 `u64` 键去重计数；`relate.rs` 复用空间哈希网格桶消除 240 步 × 300 节点的每步 `HashMap<_, Vec<_>>` 分配；`dr-doc::v3` 的 `relations_raw` 改为标量字段遍历；`OverviewView` 消除建窗期的重复初次加载与拖动固定后的重复收敛，并对「正文同段」砂线与关系弧启用视口裁剪及分档透明度合并 `PathBuilder::stroke` 批绘（同时 `dr-ui::glass::paint_rim` 对滚出遮罩的玻璃框提前裁剪）。
  - **开书进入首帧（`open_first_frame_ms`，含同段共现查询、300 节点 / 12,187 对弹簧 240 步冷算落定与首帧绘制）**：优化前（`load1m 3.47 → 3.31`）`160.47 ms` → 优化后（`load1m 3.22–3.64`）**`87.30–91.62 ms`**（满足 `benchmarks.md` Super View 首开 `≤ 100 ms` 发布档预算；视图挂载至首帧 `first_frame_ms` 由 `99.29 ms` 降至 **`73.48–76.80 ms`**）。
  - **单帧绘制（30 帧）**：优化前 `p50 = 12.24 ms`、`p95 = 14.60 ms` → 优化后 **`p50 = 8.93–9.35 ms`、`p95 = 9.46–11.22 ms`**（满足 60 Hz `≤ 16.7 ms` 与 Super View 最差帧 `≤ 100 ms`）。
  - **拖动固定后重热落定并持久化（`pin_reheat_settle_ms`）**：优化前 `372.02 ms` → 优化后 **`252.32–261.44 ms`**。
  - **铺满左栏的「岛屿」拖动和缩放（r1206 P，2026-12-06）**：作者说铺满的左栏卡。量出来重型书上拖一下岛屿一帧 56 ms，八成在每座岛的「+」上：`data::v3::creation` 每次把整本书的条目和模板序列化再反序列化一遍，看这一层能不能新建，十六座岛每帧十六遍。现在按书的快照记住每个层级的答案（`ElementOverview::can_create_in`，浮岛小卡同用）。画布外整个看不见的岛、岛里看不见的卡也不再搭（`CULL_ROOM`，画布第一帧之前照旧全搭）。岛之间的线（「正文同段」和关系弧）每帧都要重新描一遍：原来交给 `PathBuilder::stroke`，走 lyon 通用的描边（任意路径、拐角、线头）再一个个三角形拼进 GPUI 的路径，重型书上拖动一帧 2 ms、缩放一帧 6 ms。这些线总是一段弯得很缓的二次曲线、平头，现在由 `view/strokes.rs` 的 `Strokes` 按 lyon 默认的容差（0.1 px）把曲线切成直段，每段沿曲线的法线两边各让出半个线宽，铺两个三角形；画出来和 lyon 的差在容差之内（测试 `a_curve_covers_what_lyon_strokes` 拿 lyon 的结果比外框和面积）。数字见 [benchmarks.md](../benchmarks.md)「设置页与铺满左栏的滑动帧时间」。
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

## 内核 v5 · 关系摆法图上的名字（2026-11-18 作者定的）

kernel-v5 第 15 节第 51、53 条，作者「全照建议」，由 `handoff/v5-followups.md` 的 RL2 做：线上的关系名字放不下（压到已经画了的名字或卡上）的先不画，指到那条线上、或点了它连着的卡才出；先画点中那张卡连着的和指着的那条。原来缩放够大、线不多于 60 条时全画，叠着就叠着。Shift 点两头后的名字框里回车就是「建立」。照现在的：图上点线删不掉，删关系去右栏的关系卡。

RL2 在画布上用卡片和已放标签的实际显示框检查碰撞。先放指针命中的曲线名称，再放点中的卡或已选曲线的名称，余下的按线的顺序放。被挤掉的名字让出位置，曲线和箭头仍在。在已有「建立」按钮和输入法组字处理上接回车。

回归在 `dr-view-element-overview/src/view/relations.rs`（标签相撞、指针命中、卡片避让）和 `tests/element_overview.rs`（Shift 选两头、回车建立、按钮和失败留稿）。
