---
description: 改 DTO、生成绑定或常量、错误码、应用名，或手改生成目录时读取
paths:
  - 'src-tauri/src/dto/**'
  - 'src-tauri/src/app_info.rs'
  - 'src-tauri/src/error/**'
  - 'src-tauri/tauri.conf.json'
  - 'src/lib/api/bindings/**'
  - 'src/constants/generated/**'
---

# 共享类型与生成产物

- Rust DTO 用 `ts-rs` 生成 TS 类型，`cargo test` 时写入 `src/lib/api/bindings/`；枚举也必须在 `#[ts(export_to = ...)]` 指向同一目录，禁止再生成 `src-tauri/bindings/`。
- `bindings/` 只放 ts-rs 生成的类型；Rust 侧常量与默认值经测试（`codegen::write_generated_constants`）生成到 `src/constants/generated/`（`settingsConstants`、`startupPrefsDefault`、`toolsPrefsDefault`、`hotkeysPrefsDefault`、`syncConstants`、`appConstants`、`providerCatalog`），同样禁止手改。
- 后端错误统一序列化为 `{ code, message }`，`code` 为 `ErrorCode` 枚举（生成 `ErrorCode.ts`）；前端 `call` 抛出 `IpcError`，界面可按 `error.code` 分支处理。
- 两个生成目录都已被 Prettier/Oxlint 忽略；CI 会校验两处无漂移，改 DTO 或被导出的 Rust 常量后必须重新生成并提交。
- 窗口标题、托盘提示与前端品牌区的应用名只在 `app_info.rs` 定义；窗口标题在 `setup` 中设置，`tauri.conf.json` 不写 `title`。
