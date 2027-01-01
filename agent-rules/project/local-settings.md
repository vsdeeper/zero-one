---
description: 改本机设置、工作区路径映射、settings.json、凭据库或启动偏好时读取
paths:
  - 'src-tauri/src/settings.rs'
  - 'src-tauri/src/shell/**'
  - 'src-tauri/src/services/workspace.rs'
  - 'src-tauri/src/db/paths.rs'
  - 'src/lib/store/**'
  - 'src/lib/api/startup.ts'
  - 'src/lib/api/providers.ts'
  - 'src/lib/api/color-picker.ts'
  - 'src/components/model-providers/**'
  - 'src/components/hydrate-settings.ts'
  - 'src/components/Providers.tsx'
  - 'src/components/theme/**'
  - 'src/components/startup/**'
  - 'src/components/layout/components/SettingsModal/**'
  - 'src/constants/generated/**'
---

# 本机设置

- 应用数据根（`app_data_dir`）只放本机私有文件：`settings.json`、`sync.json`、`workspaces.json`、窗口状态等。用户数据根为家目录下的 `.zeroone`（Windows `%USERPROFILE%\.zeroone\`，macOS / Linux `~/.zeroone/`）；可同步内容在其下的 `data/`（主库 `app.db` 与 `assets/` 对话资源）。聊天文件在 `.zeroone/workspaces/chat/`，不同步。启动时若仍有旧目录 `workspaces/default/` 或 `plans/default/`，改名为对应的 `chat` 并保留其中文件。macOS / Linux 上 `.zeroone` 默认隐藏。
- `workspaces.json` 只由 Rust 写入，记录用户工作区 id 到本机路径的映射；聊天路径由本机 `.zeroone/workspaces/chat/` 直接算出，不写入该文件。文件不存在视为空映射；读失败或 JSON 不合法时返回错误并保留原文件，禁止按空映射写回。工作区登记（id、名称、类型）在 `app.db`，不含本机绝对路径。登记与路径映射须一起成功：`workspaces.json` 写入失败时回滚刚改过的主库登记。
- 本机 UI 偏好存放在应用数据根的 `settings.json`（tauri-plugin-store），顶层键扁平、与设置侧栏无嵌套对应：`appearance`（`themeMode`）、`startup`（`autostart` / `closeToTray` / `startInTray`）、`tools`（`colorPicker`）、`hotkeys`（`colorPicker`）、`providers`（供应商元数据 `items`，不含 API Key）、`layout`（`menu`：`overview` / `chat`）；顶层键集中在 `src/lib/store/keys.ts`，分组内局部更新用 `patchSetting`。侧栏「通用设置 / 模型」仅为视图聚合。
- `settings.json` 只由前端写入；Rust 启动时经 `settings.rs` 只读 `startup` / `tools` / `hotkeys`，变更经 `apply_startup_prefs` / `apply_color_picker_prefs` 下发。`providers` 仅前端读写。文件名与 startup/tools/hotkeys 键名以 Rust 为唯一来源，`cargo test` 生成 `src/constants/generated/settingsConstants.ts` 供前端引用。
- 供应商 API Key 存系统凭据库（Rust `keyring`，须开平台 feature），不进 `settings.json`；前端仅 set/has/delete，用 Key 的请求由 Rust 代发（「获取可用模型」可传表单未保存的临时 Key）。元数据 store 在 `src/components/model-providers/`（避免与根级 `Providers.tsx` 撞名）。
- 主题、启动偏好、取色与模型供应商元数据在 `Providers` 中经 `hydrateSettings` 统一读盘，重复触发只执行一次。
- 开机自启以 `startup.autostart` 为准，由 Rust（`shell/autostart.rs`）在启动与设置变更时同步到系统，系统状态已一致时不写；debug 构建跳过，避免开发版被注册自启。
- `startup` / `tools` / `hotkeys` 默认值只在对应 Rust DTO 的 `Default` 定义，`cargo test` 生成 `startupPrefsDefault.ts` / `toolsPrefsDefault.ts` / `hotkeysPrefsDefault.ts`；读不到或结构不合法时回落默认值。
- `sync.json` 由 Rust 写入且换库时要关池，与 `settings.json` 分文件，保持每个文件单一写入方。`workspaces.json` 同样只由 Rust 写入。
