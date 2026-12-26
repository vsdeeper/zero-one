# Zero One

Tauri v2 + React 19 + 嵌入式 SQLite 的桌面应用。Rust 负责 IPC、HTTP 与数据库，React 负责界面。

- [技术栈](#技术栈)
- [快速开始](#快速开始)
- [目录结构](#目录结构)
- [应用标识](#应用标识)
- [常用命令](#常用命令)
- [数据同步](#数据同步)
- [当前示例代码](#当前示例代码)
- [约定](#约定)
- [许可证](#许可证)

## 技术栈

- **桌面框架**：Tauri v2
- **前端**：React 19 + TypeScript + Vite 8 + Ant Design 6 + TanStack Query 5
- **后端**：Rust 2021，sqlx（运行时查询）、reqwest（rustls）、tauri-plugin-store、ts-rs
- **数据库**：嵌入式 SQLite（WAL），默认在用户数据根 `.zeroone` 下的 `data/`，无需外部服务
- **工程质量**：Oxlint + Prettier + husky + lint-staged + commitlint + GitHub Actions

## 快速开始

```
pnpm install          # 安装前端依赖（prepare 会装 husky 并生成 agent 规则）
pnpm dev              # Tauri 开发模式（首次编译 Rust 较慢）
pnpm dev:web          # 只跑前端，用假数据调试布局时更方便
```

## 目录结构

```
docs/                     非全平台能力说明（应用平台差异说明.md）
src/
  features/               功能页：一个页面模块一个目录
    overview/             工作台（含数据同步卡片）
    agent/                对话页
  components/             跨功能共享组件（Providers、theme、color-picker、layout）
  lib/
    api/                  类型化 IPC 封装；bindings/ 由 ts-rs 生成，禁止手改
    query/                TanStack Query Client
    design-tokens/        主题 token 与组件级定制
    store/                tauri-plugin-store 封装
  types/                  跨模块共享的类型
  constants/              跨模块共享的常量；generated/ 由 cargo test 从 Rust 生成，禁止手改
  utils/                  跨模块共享的纯函数
  styles/                 全局 reset 与 --app-* 变量
src-tauri/src/            Rust 后端源码
  commands/               Tauri 命令，仅做参数接收与转发
  services/               领域服务；services/sync/ 为同步编排
  shell/                  桌面壳层（托盘、开机自启、标题栏、屏幕取色）
  app_info.rs             应用显示名（窗口标题 / 托盘 / 品牌区共用）
  db/                     连接管理、连接池、实体与仓储
  dto/                    跨 IPC 的 DTO，与 DB 实体解耦
  http/                   reqwest 客户端封装
  error/ state/           统一错误、托管状态
  migrations/             SQL 迁移，按序号追加
```

平台差异见 [docs/应用平台差异说明.md](docs/应用平台差异说明.md)。前端目录与分层见 [agent-rules/frontend/directory.md](agent-rules/frontend/directory.md)、[agent-rules/frontend/layering.md](agent-rules/frontend/layering.md)；后端目录与分层见 [agent-rules/project/directory.md](agent-rules/project/directory.md)、[agent-rules/project/layering.md](agent-rules/project/layering.md)。总约定见 [AGENTS.md](AGENTS.md)。

## 应用标识

| 项                | 位置                                                                       | 当前值         |
| ----------------- | -------------------------------------------------------------------------- | -------------- |
| 显示名            | [src-tauri/src/app_info.rs](src-tauri/src/app_info.rs) 的 `APP_NAME`       | `Zero One`     |
| 安装包 / 产品名   | [src-tauri/tauri.conf.json](src-tauri/tauri.conf.json) 的 `productName`    | `Zero One`     |
| Bundle ID         | 同上 `identifier`                                                          | `com.zeroone`  |
| 包名 / 可执行文件 | [package.json](package.json)、[src-tauri/Cargo.toml](src-tauri/Cargo.toml) | `zero-one`     |
| Rust lib          | [src-tauri/Cargo.toml](src-tauri/Cargo.toml) 的 `[lib] name`               | `zero_one_lib` |

改显示名后跑一次 `cargo test`（在 `src-tauri` 下），会重新生成 [src/constants/generated/appConstants.ts](src/constants/generated/appConstants.ts)。

更换图标：准备 1024×1024 透明正方形 PNG，在项目根执行 `pnpm exec tauri icon path/to/app-icon.png`，会覆盖 [src-tauri/icons/](src-tauri/icons/)。改完需重启 `pnpm dev`；若窗口仍是旧图标，在 `src-tauri` 下执行 `cargo clean -p zero-one` 后再启动。

## 常用命令

```
# 前端
pnpm dev                 # Tauri 开发模式
pnpm build:web           # 前端生产构建
pnpm typecheck           # TS 类型检查
pnpm lint                # Oxlint
pnpm format:check        # Prettier 检查
pnpm test                # 前端测试
pnpm test:coverage       # 覆盖率（门槛见 vitest.config.ts）

# 数据库：嵌入式 SQLite，无需启动服务
# 主库默认在用户数据根 .zeroone/data/app.db；settings.json、sync.json、workspaces.json 在应用数据根

# Rust（在 src-tauri 下）
cargo check
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
cargo test               # 同时生成 ts-rs 绑定与 Rust 常量到前端
```

覆盖率门槛见 [vitest.config.ts](vitest.config.ts)。更完整的命令见 [agent-rules/frontend/commands.md](agent-rules/frontend/commands.md)、[agent-rules/project/commands.md](agent-rules/project/commands.md)。

## 数据同步

工作台「数据同步」卡片触发，经 IPC 调用 `services::sync`。只镜像本地 `data/` 与带 `.app-sync` 标记的云盘根；主库及其副档、同步管道临时文件、云盘快照与标记在镜像时跳过。`settings.json`、`sync.json`、`workspaces.json` 等本机文件不上云盘。

云盘目录在卡片里选择并校验后写入 `sync.json`；空目录或已有本应用快照的目录会写入/补写 `.app-sync`，缺标记则拒绝同步。推送用 `VACUUM INTO` 导出含 WAL 已提交数据的一致快照，再镜像资源并上传为云盘 `app-YYYYMMDD-HHmmss±HHMM.db`（本机时间加时区偏移，保留最近 3 份）。拉取先把最新快照落到 `app.db.partial` 做完整性与 schema 校验，通过后备份本机为 `app.db.bak`、关池、镜像资源并替换本地库（覆盖不可撤销，需二次确认）。

push/pull 串行执行，同步中退出会等待完成。细则见 [agent-rules/project/data-sync.md](agent-rules/project/data-sync.md)。平台受限能力见 [docs/应用平台差异说明.md](docs/应用平台差异说明.md)。

## 当前示例代码

以下仍为演示链路，落地真实业务时可整块替换或删除：

- [src-tauri/src/http/](src-tauri/src/http/) 与 `AppState.http`：reqwest 客户端示例，当前没有业务调用点
- [src/components/layout/components/PlaceholderPage/](src/components/layout/components/PlaceholderPage/)：未建设页面的占位组件
- 工作台 [StatsRow](src/features/overview/components/StatsRow/StatsRow.tsx) 的统计数字是静态演示值

## 约定

- 对话、代码注释、提交说明默认使用中文简体。
- 未明确要求不主动 commit / push。
- 提交走 Conventional Commits，格式 `<type>[scope]: <中文描述>`，只写一行标题。
- 跨 IPC 的类型只在 Rust 侧定义，TS 侧一律用 ts-rs 生成结果，避免手写漂移。

## 许可证

专有软件，保留所有权利。详见 [LICENSE](LICENSE)。未经版权所有者书面许可，不得复制、修改或分发。
