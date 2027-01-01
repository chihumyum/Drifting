# M19 素材：查看器与素材库

## HEIC 与 AVIF（2026-11-21）

**大白话。** iPhone 拍的照片多半是 HEIC，网上存下来的图有些是 AVIF。新版原来用的解码库（`image`）不认 HEIC，这里也没开 AVIF，所以这两种图：自己往素材库里放，被当成「不是图片」跳过；从 0.1 导入的，文件搬过来了，但素材库那一行只有占位、打开是「无法预览图片」，导出成稿时这张图被漏掉（这三样测过）；正文里嵌的图、条目的媒体模块读的也是这个原件，按代码看同样显示不出（没单独测）。现在改成和 0.1 一样交给系统解码，从 0.1 导入时连 0.1 留着的两份 JPEG 副本一起搬（导入马上处处能显示，不用解码），原件一个字节都不动。

**现在是什么样（按平台）。**

| | macOS | Windows | 其他 |
| --- | --- | --- | --- |
| 自己放进素材库（拖入、选文件、粘贴） | 收下原件，当场做显示副本（最长边 2048）和缩略图（256），都是 JPEG（有透明才是 PNG） | 装了商店的「HEIF 图像扩展」+「HEVC 视频扩展」（HEIC）或「AV1 视频扩展」（AVIF）时同 macOS；没装时读不出尺寸，和坏掉的 PNG 一样跳过并提示「无法导入文件」 | 同 Windows 没装扩展 |
| 从 0.1 导入的，旧版留着副本（通常如此） | 导入时连 0.1 的 `display.jpg`、`thumbnail.jpg` 一起搬进来，素材库、查看器、媒体模块、正文嵌入、链接卡、导出马上都用它们，不解码 | 同 macOS（不需要扩展） | 同 macOS |
| 从 0.1 导入的，旧版没有副本（同步来、旧版还没显示过） | 第一次要显示时（素材库那一行、打开素材、条目的媒体模块）在后台补做这两份并存进库里；之后哪里都用它们 | 装了扩展同 macOS；没装时这一行是占位、打开是「无法预览图片」，和任何解不开的图一样，不崩 | 同 Windows 没装扩展 |
| 存在库里的 | 原件（`source`，`image/heic` 等）原样；另加 `display`、`thumbnail` 两份 JPEG | 同左 | 同左 |

- **解码在哪里。** `dr-platform` 新加 `image_codec`：`SystemFormat::sniff` 按文件头（`ftyp` 里的品牌，规则同 0.1）认 HEIC / HEIF / AVIF，`dimensions` 只读尺寸，`decode(字节, 最长边)` 解成直通 RGBA。macOS 走 ImageIO（`CGImageSourceCreateThumbnailAtIndex`：总从原图做、按方向转正、解码时就缩到要的大小，画进 sRGB 位图）；Windows 走 WIC（缩放器 + 转成 32 位 RGBA；和 0.1 一样不处理方向）；别的平台一律「不可用」。新依赖只有 `objc2-image-io`（系统框架的声明，和 0.1 同一版 0.3.2），Windows 只给已有的 `windows` 加了两个模块。
- **素材库怎么用它。** `import.rs`：认 `.heic` / `.heif` / `.avif` 和对应文件头；尺寸、显示副本、缩略图都经系统解码，原件照旧原子复制。`import::make_missing_copies(库, 资源)`：只对系统格式、且缺显示副本或缩略图的资源，补做缺的那份存回库里（别的图片照旧不写回）；`previews` 做缩略图、查看器加载图片、`dr-view-page` 加载条目媒体模块时各调一次，都在后台线程。`media::decode_image` / `decode_thumbnail` 遇到系统格式也直接交给系统解。
- **从 0.1 导入（同日第二步）。** 导入器把 0.1 留在原件旁边的 `display.jpg`、`thumbnail.jpg` 查过（JPEG、完整、不超上限）原样存成这两个变体，回执记下搬了哪些、没搬的为什么，漏查也核对它们；做法和 0.1 存了些什么见 [M10「资源文件」](m10-import.md#资源文件)。上面的补做只给旧版没留副本或副本没通过检查的。
- **花费。** 导入时一张都不解（只复制两个小 JPEG）。补做只在要显示的那一刻、只对那一张解：素材库照旧只给画出来的行要缩略图，打开一个有几百张照片的库不会一次全解；做完就存着，下次直接读 JPEG。
- **导出。** 成稿（EPUB / DOCX / PDF）里的图先读原件，读不了就用显示副本（`dr-export` 的 `v3.rs`）；还没有显示副本的 HEIC 照旧被漏掉。`.driftingbook` 照旧把原件和两份副本都带上。同步照旧传全部三份，所以别的设备（包括没装扩展的 Windows）收到的是能直接显示的 JPEG。
- **顺手改的。** 读不出尺寸的图片（坏文件、这台系统解不开的 HEIC）以前是先把字节拷进库、记录写不进去才跳过，字节就留在库里没人认（还会被同步上传）；现在先看尺寸，读不出就不拷。用户看到的结果不变（一样跳过、一样提示）。
- **测试。** `dr-platform/tests/image_codec.rs`（macOS：HEIC、AVIF 原尺寸 600 × 400 和缩到 256 的尺寸，四个象限的颜色；坏的 HEIC、截断的 HEIC 报错不崩）；`dr-view-material` 的 `import` 单元测试（认扩展名和文件头、系统解出的 JPEG 副本）；`tests/system_images.rs`（GPUI 测试平台、真库）：放进 HEIC 和 AVIF，原件字节不变、`mime` 对、两份 JPEG 副本在、缩略图和查看器都显示出图且方向对，坏的 HEIC 和坏的 PNG 一样跳过且不留字节；用 dr-import-v1 的合成 0.1 库把那张图换成 HEIC 导入：旧版留着两份副本时，导入后不开素材库、不开查看器，笔记正文里嵌的这张图画的就是搬来的 `display.jpg`（字节和旧版的一样）、链接卡也是它、导出成稿带着它（600 × 400 的 JPEG）；旧版没留副本时导入后只有原件，素材库显示缩略图后两份副本已存、原件的记录和字节不变，先开查看器也一样；导入一张系统解不开的 HEIC，占位、「无法预览图片」、不补副本。`dr-view-page/tests/v5_media.rs` 的 `a_heic_without_copies_gets_them_when_a_media_module_shows_it`（只有原件的 HEIC 放进条目的媒体模块，模块加载完就画 `display.jpg` / `thumbnail.jpg`，原件不变）。`dr-export/tests/export.rs` 的 `a_heic_in_prose_exports_through_its_display_copy`。导入器那边的测试见 M10。测试图是 dr-testkit 的 `media::HEIC`、`media::AVIF`（四色象限，用 `sips` 编码，来历见 `fixtures/README.md`）。
- **截图。** `m19-capture` 最后加拍一组：0.1 导入状态的 HEIC（只有原件）开在查看器里、右栏素材库。改之前（同一程序跑在改动前的 `dr-view-material` 上）那一行是占位、查看器是「无法预览图片」；改之后四色象限正着显示、那一行有缩略图，见 [heic-light](m19/heic-light.png) / [heic-dark](m19/heic-dark.png)。这个截图程序本来已经编不过、跑不通（左栏标签改名成 `Structure`；`marker` 来源的批注不能再手写），顺手修了这两处才拍成；其余旧截图没有重拍。

**没验证的。** Windows 那一半只在 Mac 上过了 Windows 目标的 clippy，没在 Windows 上跑过（装和没装扩展两种都没跑）；没装扩展时的表现是按代码推的（创建解码器或取像素失败 → 当成解不开的图）。带方向标记（旋转 90°）的真 iPhone 照片没测：合成图都是正的，macOS 靠 ImageIO 的「按方向转正」选项，和 0.1 一样；搬来的 0.1 副本本来就是 0.1 转正过的。没拿真的 0.1 库试搬副本：测试用的是合成库里按 0.1 的文件名和格式（`display.jpg`、`thumbnail.jpg`，JPEG）放的副本，名字和格式是读 0.1 代码得来的。正文嵌入（`dr-editor`）和链接卡本身仍不会去补副本：只剩旧版没留副本、又还没在素材库、查看器或媒体模块里显示过的 HEIC，嵌在正文里时要等书再有改动或重开才换成补好的副本。图标（`image/x-icon`）这类旧版收过、新版和系统都不解的图片，只能靠搬来的副本显示，没副本就是解不开的图。

**待协调。** 没有了：同日第二步已把 0.1 的副本随导入搬过来（见上）。

## 内核 v5 T9

右栏整月按钮铺满同一个素材库，继承列表／瀑布流和素材夹的状态。「当前」区保持在上方，文件列出用处，有批注用砂点表示。2026-12-11（r1211）更新：铺满态瀑布流改用 `ObjectFit::Contain`、目标列宽 `160 px`（最多 10 列、上限 `220 px`）与真实宽高比像素高度平衡，优先完整展示图片、避免过度放大裁切；单击文件卡片直接展开复用 `dr_ui::components::sheet` 的右侧临时编辑区（内置紧凑版 `MediaPage`，只和瀑布流并排、在标签页打开与 Esc 优先关闭），双击打开独立标签页；顶栏切换器与按钮对齐 `Segmented`、`PanelIconButton` 与 `Density::rail()`。2026-12-23（作者：「没有什么让素材卡片变小的必要条件……重排、换行之类的也行」）：编辑区打开、拖宽时减少列数，卡片保持在铺满时的大小附近（`masonry_columns_beside`）；列与编辑区之间剩下的空白由卡片填满（作者：「如果和编辑区 margin 太大，可以允许一些大小调整来填满空白」）：每张稍大，或者多放一列、每张稍小，挑离原大小近的，变小算两倍；点的那张留在点它时的高度，关掉以后全部回到原位。同一天修好：瀑布流的图超过一屏时原来滚不动（卡片都是绝对定位，那一格被压成窗口的高），现在按内容的高度撑开。原来是按编辑区旁边剩下的宽重新分列，宽窗口里 180–220 的卡片会缩到 155 左右。

见[栏的铺满](k4-panel-fill.md)。

## 内核 v5 · T5 文件：素材库、瀑布流、悬停卡与查看器「用在」栏（2026-11-15）

按 [kernel-v5.md 第 6 节](../kernel-v5.md#6-正文只有一种格式档) 与 `v5-tracks.md` 的 T5（任务书 2026-11-18 删了，最后一版 `git show 64563601b:docs/rust-rewrite/handoff/v5-tracks.md`） 重做 `dr-view-material` 的右栏素材库面板与 `MediaPage` 查看器：

- **素材库一格一个文件（列表 / 瀑布流）**：顶栏左侧提供「列表 / 瀑布流」切换（按书存于本机 `local_state`，不写进同步书文档），右侧提供「新建素材夹」与直接打开系统选文件框的「+」（笔记已是普通条目，不再有下拉菜单）。列表一行一格（缩略图、文件名、「种类 · N 处」）；瀑布流为两列等宽卡片，图片与 PDF 首页保持原比例。
- **「当前」置顶与「其他」去重**：前台打开条目页时，最上方固定显示「当前」一节，按该条目页面模块的先后收集正文嵌入、正文文件链接、媒体模块和图片字段里的活文件，行尾（瀑布流在文件名下方）标出模块名；随后为「其他」一节。已在「当前」出现的文件从「其他」及各素材夹中去重隐藏；素材夹计数显示「其他」里剩余的文件数，扣成 `0` 时素材夹照常保留并显示 `0`。前台打开文件查看器或在瀑布流里钻入单个素材夹时不显示「当前」。
- **素材夹与导航**：支持多级嵌套、拖放移入与同层手动调序（`asset_folder.move` / `asset.move`）。列表里可折叠缩进；瀑布流里每个素材夹画成 `2×2` 四宫格缩略图卡，点入后顶栏显示「‹ 素材库 / 素材夹名」面包屑退回。素材夹悬停卡（`248px`）含打开、改名、在里面新建素材夹、默认收起的「移到素材夹」与「放进最近删除」。
- **文件悬停卡与「用在」跳转**：指针在一行（瀑布流里是一张图）上停一下就出，和别处的悬停卡一样，列表、瀑布流、「当前」、「最近删除」和素材夹都有（2026-12-25 修好：桌面上从 M19 起它一直被按着不出，只有截图程序看得到；手机上按住出，一直是好的）。`248px` 悬停卡顶部展示文件名与「种类 · 尺寸/页数 · 大小」；有用处时默认展开「用在」一节（每处一行：条目记号、条目名、右侧模块名），点击即切换到目标条目页、滚到对应模块或正文块，并在目标位置画一圈砂框（`UsageFlash` + `SandFrame`）后淡出；下方依次为打开、在系统里打开、改名、默认收起的「移到素材夹」与「放进最近删除」。按任务书约定不提供新建「条目 ↔ 文件」关系的入口；悬停卡里的「写批注 / 框一块写批注」两行留给 T6 接续。
- **导入、粘贴与相同字节复用**：外部拖入时列表外框显示流动玻璃，拖入指定素材夹即传给 `asset.put { folder }`（修复原先丢掉目标素材夹的问题；原混在 `src/import.rs` 的测试辅助 `place_in_media_entry` 已迁回测试）。`⌘V` 粘贴的新图片排到素材库最前（`index: 0`），默认命名「粘贴的图片 月-日 时.分」，立即画砂框并打开行内改名框全选名字。相同字节再次导入或粘贴时不新增记录，自动展开所在位置并画砂框提示复用。
- **最近删除与 `MediaPage` 查看器**：删除不弹确认框，直接走 `asset.trash` / `asset_folder.trash` 进入面板最底部的「最近删除」折叠节（悬停卡有「用在」一节，再是「恢复」与「永久删除」）；关联祖夹被删的文件按不含 `trashed` 的活集合判定。`MediaPage` 保留桌面无稿纸缩放、平移与 PDF 翻页，标题下方新增一排「用在」药丸（点击跳转并触发砂框），改名走 `asset.rename`，右上 `⋯` 菜单提供在系统里打开、移到素材夹与放进最近删除。跨模块拖放载荷统一为 `dr_ui::AssetDrag`。
- **整书视图也收文件**（T5b，2026-11-16）：从素材库把文件或素材夹拖进整书视图，落在指针下面那一章的两段之间，和拖进单章一样；斜杠「图片或 PDF…」、`⌘V` 也按章落。见 [m05-book.md 的 T5b 一节](m05-book.md#内核-v5--t5b-整书视图里放文件2026-11-16)。
- **测试**：`dr-view-material/tests/{library,actions,material,page_v3_tests}.rs` 全量更新并通过。

## 数据层第八步：素材夹、摆法、嵌入的样子、链到文件（DY，2026-11-15）

大白话：素材库能分素材夹了（数据层这边：建、改名、挪、调先后、放进最近删除时连带里面的、恢复、清除），文件能换素材夹、调先后；同样的字节第二次放进来不新增；媒体模块里同一个文件只能放一次，条目能给自己的媒体模块换摆法；正文里嵌的图记得大小、对齐和图注，PDF 没有这三项；正文能链到素材库里的文件，文件删了链接读作普通文字的样子。界面还没接（T5）。

- 命令：`asset_folder.{create, rename, move, trash, restore, purge, list}`、`asset.move`、`asset.put { folder? }`、`asset.get { usages? }`、`module.set_arrangement`；读取：`asset.list` 每项带 `folder`、`pos`，按素材夹里手排的先后给（2027-01-01 起；原来按文件编号给，素材库里拖着换先后存进去了却看不出来），`usages` 多 `link`、`field` 两种；`prose.shape` 多 `file_links`、`missing_links`。接口细节见 [kernel-v5.md 第 18 节](../kernel-v5.md#18-数据层交回留给各路的缺口)，存法见 [loro-schema.md 的 v4 → v5 第 8 条](../loro-schema.md#v4--v5)。
- 这一节在本模块里只改了能编译的最小处：查看器上画的区域批注改成按文件写（`CommentPartDto::Media { asset, region }`）。
- 审查以后补的（2026-11-15）：拖进素材库的文件不再建条目，外壳把没放进任何媒体模块的文件列成独立的素材（没有 `entry`、`module`）。这种文件的页面上，框一块写的批注直接挂在文件上（目标 `{kind: "asset"}`，`CommentPartDto::Region`），改名走 `asset.rename`，没有说明这一项。`regions::listed(items, id, place)`：媒体项的页面只列这个条目、这个模块上指着这个文件的批注，加上直接挂在文件上的；只在素材库里的文件的页面只列直接挂在文件上的。测试：`page_v3_tests.rs` 的 `a_file_only_in_the_library_takes_a_region_comment_and_a_new_name`、`a_media_page_lists_its_own_entrys_comments_and_the_files`。旧面板菜单里的「关系」对这种文件也能写出指向文件的关系，T5 重做面板时不留这个入口（任务书 T5）。
- 测试在 `dr-workspace/tests/commands.rs`：`asset_folders_nest_rename_move_and_keep_their_order_across_reopen`、`trashing_a_folder_takes_its_files_and_folders_and_comes_back_both_ways`、`purging_a_folder_deletes_the_bytes_of_its_files`、`a_prose_link_to_a_file_is_a_usage_and_reads_as_text_while_the_file_is_trashed`、`the_same_bytes_put_again_give_back_the_file_already_there`、`an_entrys_own_media_arrangement_overrides_the_templates_and_falls_back`、`a_file_goes_into_a_media_module_once`、`an_embedded_images_size_alignment_and_caption_persist_and_a_pdf_has_none`、`a_trashed_file_hides_its_relations_and_unlocates_its_comments_until_restored`。

## K4 G4 v3 关联读取接口交回

素材库「当前」的 v3 分支直接识别外壳 `Target::Entry { id, module }`，
按条目读取素材关系，不经过 `book::nav_target`。关系端点本来不带模块，
所以同条目的不同正文模块共享关联素材。`dr_view_material::v3::related`
只读有效关系；回收祖先后隐藏关联，恢复后重现，不把过滤结果写回。
快速切页／切书会取消旧请求，并按请求序号核对结果；等待期间不沿用前页结果。
v2.2 保留原筛选路径。

这一准备依赖 F6 将 v3 素材／素材夹填入书快照、补素材 Target 的存在判断和
页面导航，依赖 K2 提供版本明确的 material.*／material_folder.* 与素材批注
命令。G4 尚未完成 v3 新建、导入、移动、改名、删除及区域批注的窗口验收，
不能将已有 v2.2 M19 结果用于 v3。关系写入将消费逐项命令，不整份替换关系。
测试来源为 dr-testkit v3 种子；本批主流程冒烟见 [M41](m41-export.md)，
不代表素材写入已验收。切换前统一功能验收由整合者安排；heavy、截图目检和 UI 打磨按 11-10 新规暂缓。全套检查与本批交回范围见 M41 的本次交回，素材写入仍待续接。

2026-11-08。第一部分：图片和 PDF 的缩放、平移、翻页，和画在上面的区域批注（下面前几节）。第二部分（同一天）：右栏「素材库」标签，素材夹树的拖放、多选、移动，拖入和粘贴文件导入，见[「第二部分：素材库」](#第二部分素材库)；给 M23 的接口写在[那一节的末尾](#给-m23-的接口)。计划见 [modules.md 的 M19](../modules.md)。代码在 `next/crates/dr-view-material/`。第三部分补素材页动作菜单，见本文末尾。素材笔记已使用 F4 的列表、任务块、代码块、提示框、表格和斜杠菜单；这不等于旧版笔记的任务 → TODO 自动投射已经补齐。M19 尚未完成，逐项缺口见「待协调」及第三部分的核对。

## 做了什么（大白话）

1. **图片和 PDF 素材有了自己的整页。** 以前打开它们是一个空的正文编辑器；现在是一个查看器：上面是标题和描述（就地改，标题回车或离开就存，描述离开就存），下面是画面。页面不放在稿纸上，直接铺在桌面上占满宽度，图片（或 PDF 的当前页）自己就是桌上抬起来的那张纸，和旧版桌面壳一样。文字素材（作者的笔记）还是在正文编辑器里打开。
2. **缩放。** ⌘ + 滚轮、触控板捏合、工具栏的 − 和 +（每次 1.25 倍），或者 ⌘= 和 ⌘-。以指针所在的点为中心缩放：那一点在屏幕上不动。范围是「适配大小」的 0.5 到 6 倍。点工具栏中间的百分比、双击画面或 ⌘0 回到适配。
3. **平移。** 放大以后拖动画面，或者直接用滚轮（不按 ⌘），画面跟着走。适配大小或更小时没东西可移，画面回到正中。新加的一条：拖得再远，也至少留 48 px 在台面上（旧版能把图拖丢）。
4. **怎么适配。** 图片最大到它自己的像素大小，不放大糊掉；PDF 页最大 1.8 倍、最小 0.18 倍（这两条照旧版）。新的一条：画面四周留 16 px 桌面，顶上让出工具栏那一条（56 px），有多页时底下再让出翻页条那一条（64 px），所以适配大小时工具栏和翻页条都不压在画面上（旧版是盖在上面的）。
5. **PDF 翻页。** 一次看一页。底部一个玻璃药丸「‹ 2 / 3 ›」，或者按 ← / →。每一页都按它显示出来的大小（再乘屏幕倍率）渲染，不糊；放大以后停手 120 ms 再按新大小重画一次（大小差 15% 以上才重画），一页最多 4096 × 4096 像素。
6. **区域批注。** 工具栏第一个按钮「框选批注」，按下后画面上的光标变成十字，拖出一个矩形；松手的地方浮出和审阅里一样的撰写框（批注 | TODO、一张纸片、取消和保存），写的时候那块矩形一直用虚线框着（旧版松手就不见了）。存下的批注记住这块矩形：存的是它占图片（或那一页）的比例，所以怎么缩放都不走位；PDF 还记着页码。拖得太小（不到画面的 1%）不算。Esc 结束框选，存完一条也自动结束。
7. **矩形怎么画。** 用砂笔干框（和侧栏选中格子的那种笔触同一套）：平时淡淡的在那儿，指针指着更深，被选中时沿着框重新画一遍；已解决的更淡。每个矩形固定一笔，不会每次换样子。左上角一个砂笔印章，里面是编号（印章用批注色或 TODO 色本色，深色主题下压在浅色图上也看得见）。TODO 用 TODO 色，批注用批注色，和审阅卡一样。
8. **右边的批注列。** 有批注或正在框选时出现，300 px 宽。按阅读顺序排：有区域的按页、从上往下，然后是挂在整条素材上的；编号和画面上的印章一致。指着一张卡，画面上对应的矩形变深；指着矩形，对应的卡亮起来。点卡就选中它、翻到它那一页；卡上可以「解决」和「重新打开」。

## PDF 用哪个库：hayro

结论：**用 hayro**。

| | hayro 0.9.0 | pdfium-render 0.9.5 |
| --- | --- | --- |
| 是什么 | 纯 Rust 写的 PDF 光栅化器（Laurenz Stampfl，typst 那边的人） | 一层 Rust 包装，真正干活的是 PDFium（Chromium 里的 PDF 引擎，C++） |
| 许可 | Apache-2.0 或 MIT；依赖也都是 Apache-2.0 / MIT / BSD-3-Clause。随包内嵌的 14 种标准字体是 Foxit 字体（PDFium 的 BSD-3 许可），CMYK 用的 ICC 是 CC0。`cargo xtask check` 的许可门禁全过 | 包装 MIT 或 Apache-2.0；PDFium 本身 BSD-3 / Apache-2.0 |
| 要另装的东西 | 没有：编进程序里，代码里禁止 `unsafe` | 要另拿 PDFium 的二进制：macOS 系统不带，得从 bblanchon/pdfium-binaries 下载每个平台的动态库跟着应用一起发（再签名），或者自己编静态库。按这次的约束不下载，所以没有实测它 |
| 体积 | 发布版试跑程序 6.86 MB，只有 PNG 编码的对照程序 0.57 MB：多出约 6.3 MB（其中标准字体和 CMap 约 0.55 MB） | 没下载，没量 |
| 渲染质量 | CPU 光栅化（vello_cpu），有抗锯齿；回归测试里有 1000 多份取自 pdf.js 和 PDFBox 测试集的 PDF。不支持加密的 PDF，也不支持混合模式、隔离组、挖空组等少数特性 | 最全：Chrome 自带的 PDF 阅读器就是它，加密和表单都支持 |
| 速度（试跑，发布版，负载 57，只作参考） | A5 一页：1 倍第一次 9–26 ms（含第一次加载字体），2 倍 0.5–1.7 ms，4 倍 2.5–8.3 ms | — |

为什么选 hayro：不用另装任何东西，许可干净，作者放进来的参考资料（看、放大、圈出来批注）它都画得好。代价是加密的 PDF 打不开（页面上显示「无法打开 PDF」），以及少数复杂特效画不全。以后真遇到大量画不好的文件，再考虑 pdfium，那时先要定下它的二进制怎么跟着应用分发。

**中文。** PDF 里没嵌字体的中文（文件里只写了个字体名，比如 `STSong-Light`），hayro 默认画不出来。我们把界面自己带的 Drifting Sans（思源黑体的字形）交给它做中、日、韩文字的回退，测过能画出来；其余没嵌的字体回退到最接近的标准字体。

## 定下的事

- **图片和 PDF 素材整页交给模块画。** 外壳新加了 `pages::add_page_view`：打开页面前先问模块，模块答了就不开正文编辑器。文字素材不答，照旧进编辑器。
- **页面铺在桌面上、全宽，没有稿纸。** 和旧版壳模式一样，图片自己就是那张纸。
- **区域存比例（0–1），PDF 还存页码（从 1 起）。** 读出来超出画面的当作没有区域（F1 的规则，旧版 `parseMaterialRegion`）。
- **`comment.create` 多了 `region`。** 只能挂在图片或 PDF 素材上，不能和 `range` 同时给；`comment.list` 每条多一个 `region`。
- **图片先读 display 变体，没有就读原文件。** 解码后最长边限 4096 px（显示变体本来就有上限；没有它时防原图太大）。

## 外壳和共用文件里的挂接点

| 文件 | 改了什么 |
| --- | --- |
| `dr-shell/src/pages.rs` | 新的登记口 `add_page_view(cx, \|target, PageViewHost, window, cx\| Option<ModulePage>)`；`ModulePage { view, focus }`、`PageViewHost { workspace, library, book_id, book }` |
| `dr-shell/src/workspace/editors.rs` | `prepare_editor` 先问 `page_view_for`，有答案就存成 `PageEditor::module(page)`（不开编辑器）；`PageEditor` 多一个 `module` 字段；`Workspace::module_page(&Target)`；「焦点给当前页」把模块页的焦点当编辑器一样：素材标签到前面时页面拿键盘（←/→ 立刻能翻页），切回章节时编辑器把键盘拿回去 |
| `dr-shell/src/workspace/stage.rs` | `paper()` 遇到模块页：直接铺在桌面上、全宽，不画稿纸 |
| `dr-workspace` | `CommentCreateIn.region`、`CommentInfo.region`、`dto::Region`（`to_model()` 校验）；能力清单的两个快照跟着更新（只多了 `region` 和 `comment.create` 的一句说明） |
| `dr-view-review/src/composer.rs` | 撰写框的锚点改成 `Anchor::Range` 或 `Anchor::Region`；新的 `CommentComposer::for_region`；`new` 的签名没变 |
| `dr-ui/src/sand/mod.rs` | `SandFrame` 加了 `.rest(强度)`（没选中时留着的淡框）和 `.seed(种子)`（固定一笔）；不用这两个时和原来一样 |
| `dr-testkit/src/media.rs`（新） | 合成的 PNG（一张地图）和 PDF（三页 A5 的潮汐笔记：Helvetica 和没嵌字体的中文） |
| `dr-i18n/keys.txt` | 十九个旧版词条：放大、缩小、适配窗口、框选批注、结束批注、提示语、第几页、整条素材、加载中、无法预览、上一页、下一页等 |
| 应用（`app/drifting`） | `main.rs` 在 `dr_view_elements::init(cx)` 后面加了 `dr_view_material::init(cx)`；`Cargo.toml` 加依赖 |

## 截图

`DRIFTING_FONTS_DIR=… cargo run -p dr-view-material --features capture --example m19-capture -- ../docs/rust-rewrite/modules`（在 `next/` 下）。离屏画整个外壳，书是 dr-testkit 的《慢钟》，图片和 PDF 是 dr-testkit 的合成画面，上面的批注是截图程序现写的。2 倍像素 2560 × 1600，压成 256 色，每张 0.14–0.27 MB。

| 画面 | 浅色 | 深色 |
| --- | --- | --- |
| 图片素材：标题和描述，图在桌上；湖上一条批注（被选中，框刚重画过）、街区上一条 TODO（指针指着，卡亮着），右边三条批注，最后一条挂在整张图上 | [image-light](m19/image-light.png) | [image-dark](m19/image-dark.png) |
| PDF 第一页：中文那一行有一条批注（Drifting Sans 回退画的中文），底部翻页条「1 / 3」，右边两条批注（第二条在第 2 页） | [pdf-light](m19/pdf-light.png) | [pdf-dark](m19/pdf-dark.png) |
| 放大 2.2 倍、框选中：工具栏「框选批注」亮着，下面一行提示，正在拖的虚线框 | [draw-light](m19/draw-light.png) | [draw-dark](m19/draw-dark.png) |
| 松手后撰写框出现在松手处，那块矩形还框着 | [compose-light](m19/compose-light.png) | [compose-dark](m19/compose-dark.png) |

## 数字

截图程序顺手量的（debug 构建，离屏，负载 40–50，**只作参考**；同一天负载更高时量到的三个数是 817.8 / 563.6 / 473.6 ms）：

| 项 | 数 |
| --- | ---: |
| 打开图片素材页到画面出来（读 1600 × 1000 的原图、解码、转成 GPUI 位图） | 971.3 ms |
| 打开 PDF 素材页到第一页画出来（读文件、hayro 打开、按显示大小渲染第一页） | 451.1 ms |
| 翻一页到这一页画出来 | 594.5 ms |

debug 构建里 hayro 和图片解码都没优化，发布版会快很多（试跑的发布版一页 A5 渲染 0.5–26 ms，见上面的表）。这几个数里大半是离屏测试平台一帧一帧推进的等待，等空闲时用发布版再量。

## 测试

- `dr-view-material`：
  - `viewport` 单元测试：指针下的点缩放不动、缩放上下限、适配大小才不能平移、拖远了留 48 px、工具栏和翻页条那两条让出来、图片不放大和留边、PDF 留边和倍率上下限、画面框和比例互算、渲染倍率不超像素上限和 15% 才重画。
  - `regions` 单元测试：拖出的矩形夹在画面里、太小不算、按页再从上往下排和编号、指针下取最小的那个。
  - `media` 单元测试：图片解码成 GPUI 的 BGRA、超过 4096 缩小、坏文件报错；PDF 三页的尺寸、按倍率渲染、红框在该在的地方、坏 PDF 和不存在的页报错；标准字体的字画出来了，有字体时中文也画出来了。
  - `tests/material.rs`（GPUI 测试平台，真书库）：图片适配、⌘ + 滚轮以指针为中心放大（指针下的点不动）、捏合、拖动平移、工具栏 +、双击回适配、适配时普通滚轮不动；PDF 三页、按显示大小渲染、→ 和 ← 翻页、翻过头停在最后一页、放大后重画得更大；没框选时拖动不出撰写框、框选时太小不算、真的框出来撰写框带着第 2 页的区域、存下后列里多一条并选中、框选结束；列按页排、选中第 3 页的那条就翻到第 3 页、指针指着矩形、点矩形选中它；素材的文件没了显示无法预览。
- `dr-shell`：`a_module_draws_a_whole_page_instead_of_an_editor`（模块答了就不开编辑器、章节照旧开编辑器、关标签放掉模块页）。
- `dr-testkit`：合成 PNG 和 PDF 的格式（PDF 的交叉引用指得对）。
- `dr-workspace`：`region_comments_sit_on_image_and_pdf_materials`（PDF 素材上的区域存下、列出来带着它；浮动、文字素材、章节、超出画面、和 `range` 一起给都拒绝）。
- `dr-ui`：`a_resting_frame_stays_faint_and_keeps_its_stroke`（`SandFrame` 的静止强度和固定笔触）。

## 待协调

1. ~~**全屏（旧版的 ⤢ 灯箱）没做。**~~ 2026-12-17 做了，见[文末同日一节](#2026-12-17全屏查看批注列换成审阅卡r1217-mt)。
2. **来源说明仍缺**：AI 生成信息、曾是谁的设定图。（原来这里还算上「通用关联的关系标签/选择器」：内核 v5 第 19 节关系重做以后关系只连条目，图片、PDF 上不再挂关系，这一项不再是缺口。）⋯ 菜单的「用默认应用打开」「移到素材夹」「删除素材」已在第三部分补上；笔记的任务 → TODO 开关尚缺实际投射行为，不能只放一个开关。
3. ~~**HEIC 读不了**（旧版靠系统解码）。~~ 2026-11-21 起 HEIC、HEIF、AVIF 交给系统解码，见[「HEIC 与 AVIF」](#heic-与-avif2026-11-21)。图片导入的 display / thumbnail 管线已由第二部分 `import.rs` 实现（2048 px / 256 px，PDF 首图）。
4. ~~**列里的卡比审阅卡简单**：没有双击编辑、来源卡、删除、转 TODO（这些在右栏审阅里能做）。~~ 2026-12-17 列里的卡换成了审阅卡本身，见文末同日一节；「转 TODO」随内核 v5 T6 去掉待办种类，两边都没有了。
5. ~~**从审阅卡跳到区域批注**：会打开素材页，但还不会选中那条、翻到那一页。~~ 2026-12-28 做了（RMS-038）：素材页读完文件和批注后跟着 `ReviewFocus` 的跳转走，翻到那一页、选中那个框；图集里的批注也打开这个文件自己的页（按文件的 id），不再另开一个同名标签。
6. **加密的 PDF 打不开**（hayro 不支持），页面上显示「无法打开 PDF」。
7. **深色主题下，白色 PDF 页上的区域框偏淡。** 砂笔在深色主题里往白里提（为了压在深色桌面上），落在白纸上就淡了。要不要让画面上的砂笔不提亮，留给设计定。
8. 截图时用的是另一个工作区已经构建好的字体缓存（只读，`DRIFTING_FONTS_DIR`），这个工作区没有构建字体。

## 代码位置

- `next/crates/dr-view-material/src/page.rs`：整页（页头、台面、工具栏、翻页条、矩形、批注列、撰写框）。
- `next/crates/dr-view-material/src/media.rs`：读文件、解码图片、hayro 渲染 PDF、中文回退字体。
- `next/crates/dr-view-material/src/viewport.rs`、`regions.rs`：缩放平移和矩形的计算。
- `next/crates/dr-view-material/examples/m19-capture.rs`：截图。

## 第二部分：素材库

### 做了什么（大白话）

1. **右栏「素材库」标签有了自己的面板。** 以前外壳只是把素材夹和素材一行行列出来；现在由 `dr-view-material` 画（外壳新加的登记口 `pages::set_library`，和「帮手」标签同一种写法，单独一个提交）。
2. **头一行。** 左边「当前」：打开后只列和前面那一页（章节、要素、素材……）有关联的素材；中间「8 素材」；右边三个按钮：审阅与素材（打开那个全屏视图）、新建素材夹、+（下拉两项：「笔记」新建一条笔记并打开来写，「从文件导入图片或 PDF…」打开系统的选文件框）。
3. **一棵素材夹树。** 素材夹是细行，用结构字体，前面是展开箭头和文件夹图标，后面是它下面一共有几条素材；素材是高一点的格子：素材记号、一个 32 px 的缩略图（笔记是一个纸的图标）、标题，标题下面一行淡字——笔记显示开头几个字，图片和 PDF 显示「图片」「PDF」。素材夹按名字排，素材有标题的在前、按标题排（数字按大小），没标题的在后。前面正打开的那条素材，砂笔框围着它。
4. **点击。** 点素材打开它（双击保持标签），点素材夹展开或收起；⌘ 点一下加选或减选，⇧ 点一下选一段，被选中的几行底下有一层淡色；⌥ 点素材夹把它里面的全部展开或收起；⌘A 全选，Esc 取消。新建的素材夹、笔记和导入的文件，都放进最后点过的那个素材夹（点列表底下的空白处回到最外层）。
5. **悬停卡**（和别处一样，没有右键菜单）：素材有「打开」「在系统 app 中打开」（图片和 PDF）「重命名」，素材夹有「在其中新建素材夹」「全部展开」「全部收起」「重命名」；都有「移动到素材夹…」——卡里直接列出最外层和每个素材夹的路径（「东岸 / 旧城」），点一下就移过去，它现在所在的那一个是亮着的、点不了；最后是删除（红字）。如果这一行在一组多选里，卡就对整组：「将 3 项移动到素材夹…」「删除 3 项」。删除前先问一句（旧版的原话）；素材夹删掉时，里面的东西挪到上一层，不会删素材。
6. **重命名**就在行里：名字变成输入框，回车或点别处保存，Esc 放弃。新建的素材夹一出现就进入重命名。
7. **拖动。** 把一行（或它所在的那组）拖到素材夹上就移进去，拖到某条素材上就移进那条素材所在的素材夹，拖到列表空白处就移到最外层；拖着的时候指针下面跟着一张小卡（标题，或「3 素材」），能放的地方底下浮起一层淡色。素材夹不会被移进它自己或它下面的素材夹（F3 会拒绝，它留在原地）。
8. **导入文件。** 从系统里把文件拖进来（拖到哪个素材夹就进哪个），或者复制了图片或文件以后在面板里按 ⌘V，或者用 + 里的选文件框：图片（PNG、JPEG、GIF、WebP、BMP、TIFF）和 PDF 变成素材，标题是文件名去掉扩展名；导入时就生成显示用的副本（最长边 2048 px）和缩略图（256 px），PDF 生成第一页的缩略图。别的文件（Word 等）跳过，底部提示「无法导入文件：……」列出名字。导入期间面板顶上有一行「导入中…」。（当时 HEIC 也跳过；2026-11-21 起 HEIC、HEIF、AVIF 也收，见[「HEIC 与 AVIF」](#heic-与-avif2026-11-21)。）

### 定下的事

- **素材库的面板由模块画。** 外壳只负责在标签里放它（`set_library`），没有登记模块时照旧自己列。
- **移动是一条一条的命令。** 移 3 项就是 3 步撤销，和 F3 现在的命令粒度一致；以后需要可以合成一步。
- **缩略图在导入时就做。** 现成没有缩略图的旧素材，面板第一次要显示时在后台做一个（不写回库里）。
- **「当前」按关系筛。** 读 F3 的 `relation.list`（前面那一页的全部关系），另一端是素材的就算。

### 外壳和共用文件里的挂接点

| 文件 | 改了什么 |
| --- | --- |
| `dr-shell/src/pages.rs`、`workspace/{mod,sidebar}.rs` | 单独提交 ab2a2c6f：`set_library`、`library_for`；`Workspace.library_panel`（每个半栏一份，换书时清空）；`right_header` / `right_body` 的「素材库」先问模块 |
| `dr-ui/src/components/cell.rs` | `SandCell` 加了 `.lead(元素)`（最前面放自己的东西：展开箭头和图标、缩略图）和 `.subline(文字)`（名字下面一行淡字，行高跟着变）；不用时和原来一样 |
| `dr-i18n/keys.txt` | 26 个旧版词条（素材夹的菜单和提示、导入、删除确认、数量） |
| `dr-view-material` | 新模块 `library`、`folders`、`import`、`previews`、`card`；`init` 里登记素材库和快捷键 |

### 截图

同一个截图程序（`m19-capture`）多拍两组。

| 画面 | 浅色 | 深色 |
| --- | --- | --- |
| 中间是打开的「东岸速写」，右栏素材库：东岸（里面是旧城）和潮汐展开，缩略图，正打开的那条有砂笔框，两条笔记被多选（底下一层淡色），笔记显示开头几个字 | [library-light](m19/library-light.png) | [library-dark](m19/library-dark.png) |
| 指着「潮汐笔记」的悬停卡：打开、在系统 app 中打开、重命名、移动到素材夹（最外层和每个素材夹，「潮汐」亮着）、删除素材 | [library-card-light](m19/library-card-light.png) | [library-card-dark](m19/library-card-dark.png) |

### 测试

- `folders` 单元测试：数字按大小排；素材夹在前、有标题的素材在前；素材夹的数是它下面全部的；只看关联时没有内容的素材夹不列；素材夹不能移进自己下面；路径；点击、⌘ 点、⇧ 点、全选、清空、对整组还是单行。
- `import` 单元测试：按扩展名和文件头认图片和 PDF，Word 不认（HEIC 当时不认，2026-11-21 起认）；显示副本和缩略图的尺寸，不透明的存 JPEG；PDF 第一页缩略图。
- `previews` 单元测试：开头几个字的截取。
- `tests/library.rs`（GPUI 测试平台，真书库）：拖进来的两张图和一个 PDF 变成素材、进了那个素材夹、Word 文件跳过、显示副本和缩略图都在；复制的图片按 ⌘V 变成「粘贴的图片」；新建素材夹进入重命名、输入名字回车后改名；多选移进素材夹、它展开、父素材夹不动；素材夹移进自己下面时留在原地；删除；⌥ 展开全部、全选、Esc 取消。
- `dr-shell`：`a_module_draws_the_library_tab`（登记后每个半栏问一次，之后留着用）。

### 待协调

1. **「展开预览」**（旧版行内展开大图或整段笔记）没做。（原来这里还算上**关联**（行内的关系标签、「关联…」）：内核 v5 第 19 节去掉了条目页的「关联」模块，关系只连条目，文件上不再挂关系，素材库里也就没有它了。）
2. **拖动的截图没有。** 离屏截图程序模拟不了从系统拖文件进来；行与行之间的拖动在测试里用 `move_to` 覆盖了，真窗口里的拖动手感没看过。
3. **移动不是一步撤销**（见上）。
4. ~~**审阅里的区域批注卡**（第一部分的待协调）还在。~~ 2026-12-17 素材页的列换成了审阅卡，见文末同日一节。

### 给 M23 的接口

M23「审阅与素材」可以直接用这些（都在 `dr_view_material` 下）：

| 用来做什么 | 接口 |
| --- | --- |
| 一张素材卡 | `card::MaterialCard::new(id, &MaterialInfo).width(168.0).selected(bool).on_click(…)`：缩略图（或笔记开头几个字）、素材记号和标题、下面一行淡字；选中时砂笔框围着 |
| 卡的零件 | `card::thumb(&MaterialInfo, 边长, window, cx)`（方形缩略图或图标）、`card::subline(&MaterialInfo, cx)`（笔记开头几个字 / 「图片」「PDF」）、`card::kind_label(kind, cx)` |
| 缩略图和开头几个字 | `previews::thumbnail(asset, MediaKind, cx) -> Option<Picture>`、`previews::first_words(material, cx) -> Option<String>`：没做好时返回 `None` 并在后台做，做好了重画窗口；全应用共用一份 |
| 素材夹树 | `folders::Tree::new(&book.folders, &book.materials, 只看这些: Option<&HashSet<String>>)`，然后 `.entries(&展开的, 收窄)`（`Entry::Folder { id, name, depth, open, count }` / `Entry::Material { id, depth }`）、`.total(素材夹)`、`.subtree(素材夹)`、`.within(甲, 乙)`、`.path(素材夹)`、`.choices(&Selection, 当前, 最外层的名字) -> Vec<Choice { folder, path, current }>` |
| 选择 | `folders::Selection { materials, folders }`、`Selection::of(&行键)`、`folder_key(id)` / `material_key(id)`（`f:` / `i:`）、`folders::Picker`（`click(键, ⌘, ⇧, &顺序)`、`all`、`clear`、`target(键)`、`keep(&顺序)`） |
| 命令（放后台线程跑） | `folders::move_to(lib, book, &sel, Option<&str>)`、`create_folder(lib, book, 名字, 父)`、`rename_folder`、`rename_material`、`delete(lib, book, &sel)` |
| 导入 | `import::import_paths(lib, book, 素材夹, &[PathBuf]) -> Report { imported, skipped }`、`import_path`、`import_bytes(lib, book, 素材夹, 字节, 标题)`、`kind_of_path`、`kind_of_bytes` |
| 拖动 | `library::MaterialDrag { selection, label }`：M23 的卡用 `.on_drag(MaterialDrag { … })` 拖出来，放到素材库的素材夹上就会移进去；反过来素材库拖出来的也是它，M23 可以接 |
| 打开着的素材库面板 | `library::panels(cx)`；`LibraryPanel` 的 `select`、`set_open`、`set_open_all`、`move_to`、`import_paths`、`paste`、`new_folder`、`new_note`、`ask_delete` 都是公开的 |


## 第三部分：素材页动作菜单（旧模块收尾）

2026-11-08，分支 `codex/legacy-m19-actions`，基线含 main `037a1d74`（及 M41 交回提交）。只补旧版 `MaterialEditorView.tsx`、`EditorTopBar.tsx` 和 `MaterialFolderPicker.tsx` 已有行为；不把本里程碑当作整个 M19 完成。

- 图片和 PDF 的 ⋯ 菜单增加「用默认应用打开」，交给系统的是书库拥有的 source 原件，绝不使用 display/thumbnail；手机上改为用分享页交一份同名拷贝（[phone-ios.md](../phone-ios.md)）。元数据或原件缺失时显示旧版的「无法打开文件：…」。GPUI 的 `open_with_system` 不返回系统处理结果，所以默认应用接管后的系统错误反馈仍须作者在目标系统手测。
- 笔记、图片和 PDF 都有「移动到素材夹…」：列出根及完整素材夹路径，当前位置有勾；也能输入名称，在根新建素材夹并移入。名称去掉两端空白，空名称不提交。命令仍是既有的 `material_folder.create` / `material.update`，创建和移动分别撤销，保留已有命令粒度。
- 「删除素材」使用旧版的标题确认句。取消和 Esc 不改数据；确认成功才关对话框，外壳原有订阅关闭已删除的素材标签；失败留在对话框并提示。提交中不重复写、不允许关闭。
- 素材模块通过 `pages::add_page_menu` 注册自己的动作；没有改外壳、输入法或默认运行配置。文字笔记不出现原件打开项；历史入口及危险操作末置由现成菜单组合保留。
- 八条文案从旧版九种语言同步。实现：`dr-view-material/src/menu.rs`；契约：`tests/actions.rs`；真实窗口流程：`dr-cli/scenarios/material-actions.json`。

### 此次逐项核对后的剩余

| 类别 | 结论与代码依据 |
| --- | --- |
| 真缺：笔记任务自动投射 TODO 和开关 | 旧版 `MaterialNotePage.tsx` 调 `note-todo-links.ts`，按 `taskTodos` 扫描/同步任务；Rust `MaterialInfo.task_todos` 与 `MaterialUpdateIn.task_todos` 目前只有存取；`dr-editor` 已能读取关联 TODO 状态，点击任务框会完成／重开对应 TODO，且有双向状态契约。剩余是自动创建／关联、对账和开关；现有 `todo.project` 只处理正文段首文字标记，并拒绝素材文档，不能直接充当这条投射。 |
| 真缺：来源 | 模型 `dr-model/src/book.rs` 保留 `Material.provenance`，`dr-workspace/src/dto.rs::MaterialInfo` 未暴露。需一个只读来源 DTO（生成模型/日期/提示词及 former portrait 的要素 id），素材页按旧版只读展开，不引入生成产品。 |
| ~~真缺：通用关联~~ | 内核 v5 第 19 节关系重做：关系只连条目，图片、PDF 上不再挂关系，条目页的「关联」模块也去掉了，这一行不再是缺口。素材库的展开预览仍缺。 |
| 真缺：区域批注卡的定位 | 列里的卡 2026-12-17 已换成审阅卡（编辑、来源、删除、解决、交给 Agent 都有，见文末同日一节；「转 TODO」随待办种类去掉）。剩下的是审阅箭头打开素材后还需模块级 `open-and-select-comment` 接口（含 PDF 页码），待外壳协调。 |
| 作者决定：格式支持 | 全屏灯箱 2026-12-17 已做（文末同日一节）；HEIC 的系统解码 2026-11-21 已做（见「HEIC 与 AVIF」）；加密 PDF 是 hayro 的已知限制，若换引擎涉及分发/安装，交作者决定。 |
| 文档过时 | 导入 display/thumbnail 已做；F4 的列表、任务块、代码块、提示框、表格与斜杠菜单已存在，不能把整类编辑能力仍列为未做。 |
| 作者手测/设计 | 系统默认应用实际接管及系统失败反馈；触控板/拖放手感；深色主题白色 PDF 上批注框的对比度与视觉决定。 |

接口核对还发现：`import_bytes` 虽有“图片或 PDF”的注释，实际 PDF 会带 0 × 0 尺寸写变体，被 F2 拒绝。当前 UI 的 PDF 导入/粘贴文件都走 `import_path`，原始剪贴板字节只传图片；本次 PDF 契约也使用真实文件入口。这是现有接口说明与能力不一致，不能凭它推断旧版产品缺了“原始 PDF 字节粘贴”，未来调用者需要字节入口时再补明确的无尺寸 source 接口。

### 验证

契约检查菜单按素材类型分流、危险项末置、原件字节、缺失原件错误、移到既有素材夹/根/新建素材夹、空名称、取消与确认删除及标签关闭。定向测试 `cargo test --locked -p dr-view-material --test actions`：4/4 通过。真实窗口用 `workspace scenario crates/dr-cli/scenarios/material-actions.json --app target/full/debug/drifting`：61/61 步通过、0 pending、`app.quit` 正常退出；通过点击/输入和 F3 回读核对，四张截图中已检查素材夹选择和原件缺失提示。素材夹对话框无裁切、当前路径有勾，错误提示清晰。证据写入忽略的 `target/acceptance/legacy-m19-actions/`，不提交生成 JSON，不碰个人书库或外部服务。媒体模块页的 `ui.wait ready` 桥接口尚不识别，因此媒体末段使用 `ui.find` 等按钮和 `state.get` 核对，没有改共享调试桥。

本分支按 AGENTS.md 完成：`cargo fmt --all --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo test --workspace --locked`（1684 passed / 0 failed / 22 ignored）、`cargo xtask check` 全通过；审计 942 个锁定 crate，0 漏洞、12 条既有 notice，既有 stale 测量证据保留，未手改。`pnpm public:check`：5228 个候选文件通过。旧版检查的共同基线由收尾主线运行并汇总，本分支单独复查公开边界。

### 第二十六批整合边界

`fe7657a1` 作为基础动作里程碑验收。现有／根素材夹的选择行虽然有 Button 角色，但没有焦点和键盘选择；新名称输入的 Enter 与 Esc 不能证明整个选择器能用键盘完成。删除确认依赖的共享按钮也需补键盘焦点。这两处仍是实现工作，已转交旧模块收尾；系统默认应用实际接管另保留作者手测。

## K4 G4 素材写入续交（2026-11-10）

媒体页标题／简介逐字段提交，失败保稿；区域批注走 v3。素材库重命名等成功才收起输入，
外部删除暂留草稿，切书及返回的代次保护阻止旧异步结果影响新页面。菜单新增通用关联，
只调用新增 `material.set_entry_link(book, material, entry, linked)` 逐条增删；保留反向、未知
类型和隐藏关系。公共只增 `Book::material_items()`／`material_folders()` 与
`BookV3.material_folders`，素材夹读取放进原有 frontier 校验；旧 Deref 不改。媒体、素材库
及菜单改用新读口。新命令的内核守卫契约放在 `dr-workspace/tests/kernel_v3.rs`；旧书目
观察拒写且深层值不变，刷新后只增目标关系且保留素材字段。

素材定向 **41/41**、内核守卫和命令覆盖门禁通过；最终全套结果见 M18（**2176/0/22**）。
`dr-view-review/scenarios/book-media-writes-v3.json` 在全新隔离 profile 上通过 **23/23、0 pending**：
保存原种子书名、从主页最近访问按钮打开图片、拖区域写批注并回读；本机最近访问由场景预置。
数据仅用 `dr-view-material/examples/v3-media-fixture.rs` 的 testkit v3-lite 和 testkit PNG。
系统窗口信息确认进程 49900 在副屏，正常退出；未截图。冒烟发现的同帧鼠标 down/move/up
丢失结束事件已修，永久 GPUI 回归先失败后通过。产品代码截至 `75bf6272`，之后只补契约和记录。

首轮全测漏更新 Agent 目录快照，使用 `INSTA_UPDATE=always cargo test -p dr-agent-tools
--test catalog generated_directory_snapshot --locked` 生成，仅加该新命令的排除行，未开放 Agent 调用；
随后覆盖门禁要求内核内有调用，已补真实守卫测试，未改白名单。失败日志保留，未手改生成证据。
文本素材的 `book-writes-v3` 窗口此前停于撰写框，仍交 F6 路由续接，未记为通过。
关联的并发、幂等、跨书拒写、撤销、隐藏数据和失败保留选择均有永久契约。没有删除 v2.2 测试。

## 内核 v4 收尾（2026-11-13）

素材「关联」对话框的条目列表浮在对话框之上（`Select::in_dialog()`，列表限高 280）；永久测试 `associations.rs` 的 `the_entry_list_floats_above_its_dialog`。`book-media-writes-v3.json` 要先造库再带 `--profile` 跑，步骤写在场景说明和 [handoff/README.md](../handoff/README.md)「真窗口验收」。

## 内核 v5（T6）：文件悬停卡写批注与三处批注查看器（2026-11-15）

- 素材库文件悬停卡（`dr-view-material/src/library.rs`）底部新增「写批注」与（图片/PDF）「框一块写批注」；当文件在全书任意位置（文件自身、媒体模块项、正文嵌入）有未解决批注时，缩略图右上角显示砂点（`dr_ui::sand::comment_dot`）。
- 文件查看器（`dr-view-material/src/page.rs`）支持按 `FrameScope`（文件自身、媒体模块项、正文嵌入）框选写区域批注（PDF 记录页码），并在右侧栏汇总列出该文件在全书三处的全部批注：文件自身置顶，随后每个用到它的条目一组，卡片带空心圆解决/重开按钮及跳回对应条目模块的箭头，不改动右栏审阅面板状态。契约测试：`dr-view-material/tests/material.rs` 的 `asset_library_viewer_lists_three_places_and_jumps_to_each`。详见 [M18](m18-review.md)。


## 内核 v5 · 框选写批注时撰写框留住键盘（2026-11-16）

**大白话。** 在查看器里框一块写批注，撰写框出来了，字却打不进去，点进输入框也一样。两处原因，都修了：

- **外壳把键盘交给了整页。** 从右栏素材库打开图片时键盘还在右栏里，外壳就没记下「这一页已经拿过键盘」。框选以后撰写框把键盘给了自己的输入框，外壳下一次重画时看见键盘在这一页里、这一页又还没记过，就把键盘交给整页（`dr-shell` 的 `Workspace::focus_page`），正好把输入框的挤掉。现在键盘已经在前面这一页里面时，外壳只记下这一页，不挪键盘（[F6](../foundations/f6-shell.md) 同日一节）。快的一下拖动（调试桥的拖动也是）按下、松开之间不画帧，正好碰上；慢慢拖时按下那一帧外壳已经把这一页记下，就碰不上。
- **点输入框时台面也收到了这一下。** 撰写框浮在台面上却不挡鼠标，点进输入框的那一下台面也收到，台面一按就把键盘收回整页（`MediaPage::stage_down`）。现在撰写框整张卡挡住下面（`dr-view-review` 的 `CommentComposer` 根上 `occlude()`）。

SC 一路（`v5-sc-scenarios`）跑场景时查出，`v5-sc-fixes` 一路修。输入框没有无障碍节点是所有 `TextArea`、`TextField` 都这样（都没有 role），调试桥打字不靠它，不是这次的原因，没改。

- 场景 `book-media-writes-v3` 里打字、保存、读回三步的 `pending` 去掉；按「Save」以后先等撰写框关上（批注在后台写，写完才关）再读回。
- 测试：`tests/v5_region_composer.rs` 的 `a_region_composer_keeps_the_keyboard_on_a_page_opened_from_a_side_column`（整个外壳：键盘在页外时打开图片，按下、移动、松开中间不画帧，外壳重画几次，打的字存进批注；撤掉外壳那处修正时存下的是空的）；`tests/material.rs` 的 `the_region_composer_takes_the_keyboard`（只有查看器：拖完打的字进撰写框，点进输入框再打的字也进去，这一下没有落到台面上；加 `occlude()` 之前失败在第二段字上）。

## 2026-12-13：瀑布流平铺展开开关与铺满/收起 FLIP 动画（r1213-polish2）

- **瀑布流展开/收起目录切换**（`folders.rs`、`library.rs`、`library_render.rs`）：新增 `Tree::all_materials_under` 与设备本地记忆项 `masonry_flatten_folders`（默认关闭）。顶栏折展按钮（`library-toggle-all`）在列表模式照旧展开/折叠全部目录；在瀑布流模式切换平铺展开——开启后平铺所有子目录中的素材叶子卡片（顶层在「当前 / 其他」分组下自动去重，钻入某目录后平铺该目录下全部后代叶子，新建素材夹时自动退出平铺以展示行内重命名），关闭后恢复目录宫格卡片。
- **铺满/收起零抽动 FLIP 布局**（`lib.rs`、`library.rs`、`library_render.rs`）：接入外壳 `pages::set_library_pane_geometry`（`LibraryPaneGeometry`），将静止态与动画态瀑布流统一为同一套确定性布局器 `compute_masonry_layout`（绝对定位画布、固定媒体高与单行字高、目录 2×2 预览格改用弹性布局）。铺满/收起动画中按 `fill_progress` 直接在起止布局矩形间线性插值（抽屉打开时收起先锁存实际主栏宽度，避免首帧跳动），动画帧内跳过悬停卡与拖拽包装并调用 `dr_ui::anim::keep_going` 保证落到精确终点，动画结束 0 px 跳变。回归：`library_v3_tests.rs` 与 `tests/library.rs::fill_and_unfill_flip_animation_has_zero_end_snap_including_from_beside_the_sheet`。

## 2026-12-13：素材查看器批注卡升级富文本与实体链接跳转

- （2026-12-17 起列里的卡换成审阅卡，富文本由审阅卡自己读，`MediaPage::rich_body` 去掉了；见文末同日一节。）`dr-view-material/src/page.rs` 的 `MediaPage` 与 `reload_comments` 同步加载 `dr_view_review::v3::Snapshot::rich_body`，`MediaPage::card` 改用 `dr_view_review::comment_rich_text` + `dr_view_review::to_ui_rich_doc` 渲染与 Entry Prose 同源的多段富文本批注，点击批注内实体链接直接打开对应条目页且阻止事件冒泡以免误改区域选中态；框选撰写框自动继承 `ProseEditor` 富文本能力与既有焦点/遮挡契约（回归：`dr-view-material/tests/material.rs::rich_region_comment_renders_full_blocks_and_opens_linked_entry`、`the_region_composer_takes_the_keyboard`、`tests/v5_region_composer.rs`）。

## 2026-12-16：素材库顶栏折展按钮统一高亮变色机制

- `dr-view-material/src/library.rs` 新增 `has_live_folders`、`any_folder_open` 与 `toggle_all_state`，`library_render.rs` 的 `library-toggle-all` 在列表模式与瀑布流模式统一对齐审阅与左栏的变色、禁用与文案语义：列表模式任一素材夹展开时强调色高亮且提示「全部收起」，全部收起时回落中性墨色且提示「全部展开」，无素材夹且「当前 / 其他」均未折叠时禁用；瀑布流模式继续跟随 `masonry_flatten_folders` 高亮/回落，且无素材夹且未平铺时禁用。回归：`dr-view-material/src/library_v3_tests.rs::library_toggle_all_state_tracks_active_accent_in_list_and_masonry`。

## 2026-12-17：全屏查看、批注列换成审阅卡（r1217 MT）

依据 0.1 对照审计（D.md 1.2、1.1）。

- **全屏查看图片和 PDF。** 2026-12-17 作者定：照 0.1 的 `LibraryItemPreview`。
  - 素材页工具栏最右多一个「全屏」（`material-fullscreen`，文案沿用 0.1 的 `memoMaterial.preview.fullscreen`），一直在。图标用砂笔的 `Icon::WindowMax`（一个方框）：四角的 `Icon::Fullscreen` 已是素材库悬停卡的「框一块写批注」，也是时间线、自定义模块的「铺满」，那几处都不改。
  - 点下去，整个窗口盖一层桌面色（`--paper-deep` 96%），放在外壳的对话框槽里（`dr_shell::dialogs::show_in`，浮在 `Layer::Dialog`）。这一层就是同一个 `MediaPage` 的灯箱模式（`MediaPage::open_lightbox`）：接着素材页当时的画面和页码，缩放、平移、PDF 翻页和按键都是素材页那一套，没有另写一份；不画工具栏、框选、区域框、纸影和批注列，PDF 的翻页条留着。右上角一个圆的关闭按钮（`material-lightbox-close`）。
  - Esc、关闭按钮、在画面上按下又在原处松开（不拖动）都关上；关上后键盘回到素材页，素材页的页码和缩放不动。
  - 0.1 里素材库卡片的缩略图和素材夹树里的图片名上写着「全屏查看图片」，实际点下去是打开素材标签页，不是灯箱；这里照 0.1 实际的做法，入口只在工具栏。
  - 回归 `tests/material.rs::fullscreen_lays_the_picture_over_the_window_and_esc_closes_it`（画出的层铺满窗口、关闭按钮在、工具栏不在、接着第 2 页、比素材页上大、→ 翻页和 ⌘= 放大在灯箱里起作用而素材页不动、Esc 关上、再开后点一下画面也关上）。
- **批注列换成审阅卡。** 2026-12-17 作者定：照 0.1 素材页的批注列（上面一行编号印，下面一张 `ReviewItemCard`）。
  - 列里每条批注：上面一行是区域的编号印和去它「用在」那处的箭头（没有就不出这一行），下面就是审阅栏的那张卡。素材页用一个自己 id（`material-<实体 id>`）的审阅视图来画（`dr-view-review` 的 `ReviewView::host`、`render_card`，见 [M18](m18-review.md) 同日一节）。
  - 所以双击原地编辑、悬停卡（编辑、查看原文、改挂、解除挂载、解决/重开、交给 Agent、打开对话、删除）、空心圆解决、展开收起、⇧F10 都和审阅栏一样。「交给 Agent」打开对话时，外壳切到当前右栏的 Agent。
  - 指着卡照旧点亮它的框，指着框照旧点亮它的卡（`ReviewFocus::point_prose`）；点卡或点画面上的框照旧选中并翻到那页，列里它的卡跟着亮成选中（`ReviewView::choose`）。卡里的链接经外壳的 `open_review_target` 打开；链到这份素材自己时，在这里选中那条。
  - 旧的素材页专用卡（只有解决/重开）和 `MediaPage::set_done`、`comment_where`、`rich_body` 去掉了。素材页关掉时调 `dr_view_review::forget`。
  - 回归 `tests/material.rs::a_card_in_the_column_resolves_deletes_and_edits_like_a_review_card`（Tab 进列里的卡、⇧F10 打开悬停卡用键盘解决，悬停卡上删除，写进书库；双击原地编辑存盘）；`the_column_reads_in_page_order_and_a_choice_turns_to_its_page` 末尾加一句：点画面上的框，列里它的卡是选中的；`rich_region_comment_renders_full_blocks_and_opens_linked_entry` 改找审阅卡的正文（`<审阅视图 id>-card-body-<批注 id>`）。


## 2026-12-22：看不见时不重算「用在」（r1222）

- 素材库面板和素材页要重读「用在」时，不再当场去读，只记下「要读」并请求重画，画到自己时才读（`LibraryPanel::want_snapshot`、`MediaPage::want_usages`）。右栏换到别的标签、栏收起、素材页在别的标签后面时，画不到，也就不读；再露出来的那一帧读一次。原来素材库只要开过一次，关掉以后每按一键仍把全书的「用在」算一遍。
- 哪些改动要重读由 `library_data::UsageChange::of` 定：别的书的改动不理；书目变了、正文里的图片或表格变了，立即读；普通打字（可能加了或删了链接）等字停下 300 毫秒再读一次（`next_usage_change`）。所以开着素材库打字时，一个新链接要停笔约三分之一秒才出现在「用在」里。
- 作者在素材库里自己做的操作（导入、改名、挪、删、恢复）照旧做完立即重读。
- 回归：`library_v3_tests.rs` 的 `a_library_behind_another_tab_reads_when_it_shows_again`、`typing_asks_for_the_usages_once_it_rests`。
