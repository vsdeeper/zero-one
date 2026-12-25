---
description: cargo 或 rustup 拉包、装工具链长时间无进度、超时或需要临时换镜像时读取
paths:
  - 'src-tauri/Cargo.toml'
  - 'src-tauri/Cargo.lock'
  - 'src-tauri/rust-toolchain.toml'
  - 'src-tauri/.cargo/**'
---

# 后端依赖下载卡住

仓库不提交国内镜像（避免 CI 国外 runner 被迫走国内源）。本机 `cargo` / `rustup` 拉包或装工具链若长时间无进度、`.partial` 为 0 字节或反复超时，应立刻中止，在**当前 shell 临时**换镜像重试，不要干等；成功后不必把镜像写进项目。常用临时手段：

- rustup：`$env:RUSTUP_DIST_SERVER="https://rsproxy.cn"; $env:RUSTUP_UPDATE_ROOT="https://rsproxy.cn/rustup"`（备选 USTC：`https://mirrors.ustc.edu.cn/rust-static` 与同前缀 `/rustup`）
- Cargo crates：本机可用 `crm`（`crm use rsproxy` / `crm best sparse-download`），或仅当前进程设镜像相关环境 / 用户级 `~/.cargo/config.toml`；勿改仓库内 `src-tauri/.cargo/config.toml` 的 registry
