---
description: 改数据同步、云盘镜像、快照推拉或同步卡片时读取
paths:
  - 'src-tauri/src/services/sync/**'
  - 'src-tauri/src/commands/sync.rs'
  - 'src-tauri/src/dto/sync.rs'
  - 'src-tauri/src/db/paths.rs'
  - 'src/lib/api/sync.ts'
  - 'src/features/overview/**'
---

# 数据同步

- 同步只在工作台「数据同步」卡片触发，经 IPC 命令（`sync_push` / `sync_pull` / `sync_preview`）调用后端；路径解析与主应用共用 `db::paths::resolve_paths`（`app_dir` + `user_dir`，`data_dir` 在用户数据根下），同步编排在 `services::sync`。
- 同步状态统一存放在应用数据根的 `sync.json`（持久化结构 `services::sync::data::SyncData`，跨 IPC 用 `dto::sync::SyncDataDto`）：云盘目录 `remoteDataDir` + 最近一次同步的方向、结果、时间、快照名、schema 版本与错误信息，以及同步基准 `baseline`（最近一次成功同步后的云盘最新快照名与本地库修改时间；失败不覆盖，换云盘目录时清空）；时间字段存 Unix 毫秒时间戳，界面再格式化为本机时区；`sync.json` 用临时文件 + rename 原子写。
- 同步预览按基准判断上次成功同步后哪一侧有改动：云盘最新快照不是基准快照即云盘有改动（其他设备推送过），本地库修改时间（主库与非空 WAL 的较大值）晚于基准即本机有改动；无基准时不下结论。不比较两侧时间先后：快照名时间是推送时刻，本地库时间是数据写入时刻，两者不可比，也不改写任何文件的修改时间。记录基准前先 `wal_checkpoint(TRUNCATE)`，避免之后关库合并 WAL 推动主库修改时间被误判为本机改动。
- `sync.json` 是本机私有文件、不上云盘（云盘路径因机器而异）；云端快照的 schema 版本只从快照文件本身读取，不另建云端清单。
- 云盘目录校验：绝对路径、非磁盘根目录、与应用数据根及用户数据根均互不包含；首次选定时必须是空文件夹并写入标记 `.app-sync`，已带标记的目录（如换电脑后指向已有同步目录）直接复用，含本应用快照但无标记的目录（之前同步过）补写标记。push/pull 只对带标记的目录镜像，缺标记直接拒绝，避免误选目录后被镜像删除。
- 同步只镜像本地 `data/` 与云盘根：资源文件（含 `assets/`）递归镜像（目标多余项删除）；应用数据根的本机文件与 `.zeroone` 下 `data/` 以外的内容默认不同步。`data/` / 云盘根内的受管项仅含库管道产物（主库及其副档、`app.db.bak` / `.partial` / `.snapshot`）、云盘快照及其副档、`.app-sync`，镜像时两侧跳过。
- push 用 `VACUUM INTO` 在本地 `data/` 生成一致快照 `app.db.snapshot`（含 WAL 中未合并的数据，推送期间写入不会撕裂快照），并转为 WAL 日志模式与主库一致（换库后首次连接无需改写文件头）；再镜像 `data/`，把快照直接复制为云盘 `app-YYYYMMDD-HHmmss±HHMM.db`（本机时间加时区偏移，界面解析后再格式化为本机时区；不覆盖、同一秒冲突带序号；不用临时名 + rename，云盘客户端会把瞬间消失的临时文件记成上传失败，半截快照由拉取前的 quick_check 拦下），云盘只保留最近 3 份；成功时记录本次 schema 版本。不带时区偏移的旧快照名不识别。
- pull 先把最新快照复制为本地 `data/app.db.partial`，以只读 + immutable 打开检查 `PRAGMA quick_check` 与 schema 版本（高于本应用迁移集合的最高版本直接拒绝），校验不通过时本地库完全不动；通过后把本机库备份为 `data/app.db.bak`（连接可用时用 `VACUUM INTO`），关闭连接池释放 Windows 文件占用，镜像云盘文件到 `data/`，清理残留 `-wal`/`-shm` 后 rename 替换本地库，最后确保重连并重建默认工作区登记与目录；失败信息带备份路径，可手工回滚。拉取从开始到重连结束处于换库窗口：关池后禁止工作区、启动连接与后台重连重新打开主库（仅同步编排可用换库专用重连）；新的对话、工作区列表/增删改与打开路径返回可读错误。拉取在关池前持有工作区锁，等正在进行的登记结束后再换库。有 agent 轮次正在运行（含启动尚未登记完成）时拒绝拉取。主库已替换后若重连、补登记或落盘失败，仍须把失败写入 `sync.json`，错误信息带备份路径。重连失败时须清掉默认工作区就绪标记，后续连库再补登记。默认工作区补登记须在 checkpoint 与写入同步基准之前完成，避免刚拉完就被预览判为本机有改动。拉取失败后前端须刷新依赖库内容的查询，因为主库可能已被替换。聊天缓存只在内存会话被 `reset_after_pull` 作废之后丢弃；忙碌拒绝或校验失败且未关池时，进行中的对话保持原界面。
- 同步涉及云盘目录的文件 IO 都经 `spawn_blocking` 在阻塞线程池执行，避免云盘占位符按需下载卡住 async worker。
- 成功与失败都写回 `sync.json`，失败再把原错误返回前端提示；push/pull 由 `AppState.sync_guard` 串行化，避免关池与换库被并发触发；关窗、托盘退出等所有退出路径在 `RunEvent::ExitRequested` 中等待同步闸门释放后再退出。
