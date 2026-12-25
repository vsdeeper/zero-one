---
description: 跑 Rust 检查、测试、覆盖率或确认数据库无需启动服务时读取
paths:
  - 'src-tauri/Cargo.toml'
  - 'src-tauri/.cargo/**'
  - 'src-tauri/rust-toolchain.toml'
---

# 后端常用命令

数据库：嵌入式 SQLite，无需启动服务。

在 `src-tauri` 下：

```bash
cargo check
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
cargo test               # 同时生成 ts-rs 绑定到 src/lib/api/bindings、常量到 src/constants/generated
cargo cov                # 覆盖率，与 CI 同参数（需 rustup 的 llvm-tools-preview 与 cargo-llvm-cov；别名在 .cargo/config.toml，排除 shell / commands / 入口文件后行覆盖率门槛 85）
```
