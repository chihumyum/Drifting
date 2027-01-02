# 导入恢复、写盘和同步

2026-12-13。适用于 `next/` 的书目格式 5。这里的路径从 `next/crates/` 算起。旧版客户端和 Hosted 网络协议保持原样。

## 导入中断后用哪份源库

`dr-import-v1/src/run.rs` 在写入新一轮 `import_run` 的事务中，检查所有尚未完成的 `importing` 和 `cancelled` 记录。包括上一轮已经写完一本、下一本还没开始的情形。每一条都必须能追到相同的 `source_sha256`。同源继续沿用逐书的映射策略检查和书目恢复点。导入已经完成的书仍按原规则跳过。

指纹来自暂存的 SQLite 和 WAL 字节。即使只改了同样长度的文字，也不能把新的操作重放到旧目标中的确定性导入 peer 上。文件重排也可能改变指纹。命令行遇到不一致会拒绝续传，需指定新目标。桌面端在校验后发现已有目标的指纹缺失或不同时，保留原目录和清单，在新目录导入。实际写入前再次核对暂存指纹，防止两次读取之间源库又发生变化。

每篇正文写入后从目标 SQLite 重读，逐段比较标记、链接、嵌入内容、表格和段落 ID。若不一致，停止导入。重复段落 ID 的修复单独记数，核对过修复后的完整正文后，才按原 ID 计算回执的源文一致性。

### 旧端交接与换库

0.1 在修订号相同时也分批核对原交接记录中的缓存摘要。缓存变化后只从持久化 Yjs 重新生成，核验通过才重新登记。打开中的文档交给退出流程，Next 继续独立检查修订号与摘要。详见[旧端交接](../v2-handoff.md)。

从本地库启动、从账号库切回本地，或给新账号的书库写样书时，账号服务保留样书写入任务。退出、恢复备份和切库均在释放旧库前等待该任务完成。设置里的 Skill 视图按窗口缓存，释放开始时要保存编辑、等待后台读写、移除缓存，并在释放期间阻止重新创建。任一待提交写入失败时，停止替换旧库。

Markdown 设置绘制时从所属窗口直接取得当前项目，书架上不显示项目目录。独立设置窗口跟随前台工作区。测试 `the_open_project_has_its_own_location_row` 覆盖这两种窗口和跟随全局目录的操作。

## 写入失败时谁持有正文

`dr-store/src/holder.rs` 保留未落盘的 Loro 操作及原提交的写入来源和附带数据。空闲维护和后续操作会重试。成功前不接受下一次写入。编辑会话向界面发送保存失败通知，持久提交事件仍在 SQLite 提交后发布。

`dr-workspace/src/workspace.rs` 保留待写文档，允许暂时超过正文缓存数量上限。淘汰、远端清除、条目和整书永久删除都须检查待写状态。退出与换库在服务排空后通过 `flush_unsaved` 等待持有者处理前面的写入。失败会阻止释放，`try_shutdown` 也会返回可继续使用的工作区。持续写盘失败时，最新输入可能只在内存中，强行终止进程或断电仍可能丢失这些输入。

## 远端更新与删除

- `dr-workspace/src/sync.rs` 只为登记信息匹配、归属有效且没有存储版本的正文或模板生成确定性的空文档。其他读取错误仍交给调用方处理。首次上传和编辑器使用相同的初始段落。
- 应用调度和集成测试通过 `SyncTarget::engine` 装配工作区。下载和校验完成后，工作区对书目、附属文档和传入所属书的正文取得书级写入权。直接导入也走同一互斥。已应用的部分会刷新索引并触发领域处理；依赖未齐、或因别的缘故还用不了的记录放一边（`dr_store::quarantine`），到时候再试，不拦后面的。模块库变化按项目更新已打开的跟随抄本。
- `dr-store/migrations/0009_purge_scope.sql` 给删除记录增加 `closes_book`。旧记录沿用原有的最后一篇文档规则。新收到的远端删除以书目删除记录和本地已无存活文档作为整书清除依据。先收到子文档的删除不影响其余文档到达。
- `Library::apply_remote_purge` 在同一事务内核对身份、删除本地数据、记录对端时间。没有本地文档时直接记删除，重复收到同一记录不会重建文档。文档正开着时这条删除放一边，关掉再删；写入失败仍会阻止确认。

## 书架的读取成本

`book.shelf` 依据每本书的文档清单、序号、时间戳和当前索引字数缓存摘要。索引追上正文后会刷新，回收站剩余天数每次重新计算。书架沿用原命令的序列化格式。桌面端从同一份摘要读取最近条目与封面数据，热力图单独读取写作日副本。`book.list` 和过期清理也使用脱离编辑会话的书目副本。实际打开项目时仍执行修复和模块跟随。

## 回归验证

在 `next/` 下执行。导入使用合成的 0.1 夹具，双端测试只连接本机 `FakeSyncServer`。书架测试检查持有者数量，不能据此推断启动耗时和内存预算已达标。

```bash
cargo test --locked -p dr-shell --lib the_open_project_has_its_own_location_row
cargo build --locked -p drifting -p dr-cli --features drifting/debug-bridge --bin drifting --bin dr-cli
target/debug/dr-cli workspace scenario crates/dr-cli/scenarios/restore.json --app target/debug/drifting --out target/acceptance/restore
target/debug/dr-cli workspace scenario crates/dr-cli/scenarios/import-on-first-launch.json --app target/debug/drifting --out target/acceptance/import-on-first-launch
cargo test --locked -p dr-import-v1 --test import
cargo test --locked -p dr-view-import --test import
cargo test --locked -p dr-store --test local --test agent
cargo test --locked -p dr-workspace --test write_order
cargo test --locked -p dr-sync --test workspace_delivery
cargo test --locked -p dr-view-shelf --test stored_shelf
```
