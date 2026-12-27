# AGENTS.md

本文件为 AI 编码助手提供本项目的工作约定。Claude Code 等工具通过 [CLAUDE.md](CLAUDE.md) 以 `@AGENTS.md` 方式导入本文件。

## 项目简介

Tauri v2 桌面应用，Rust 负责后端能力（IPC、HTTP、数据库），React 负责界面，SQLite 嵌入式存储。

## 技术栈

- **桌面框架**：Tauri v2
- **前端**：React 19 + TypeScript + Vite 8 + Ant Design 6 + TanStack Query 5
- **后端**：Rust 2021（工具链版本固定在 [src-tauri/rust-toolchain.toml](src-tauri/rust-toolchain.toml)，本地与 CI 共用，需 rustup），sqlx（运行时查询）、reqwest（rustls）、tauri-plugin-store、ts-rs
- **数据库**：嵌入式 SQLite（WAL），默认在用户数据根 `.zeroone` 下的 `data/` 可同步工作区，无外部服务
- **工程质量**：Oxlint + Prettier + husky + lint-staged + commitlint，GitHub Actions CI

## 工作方式

- 对话、代码注释、提交说明默认使用中文简体。
- 拿不准或存在冲突时先询问再改，不擅自替用户决定；需要确认选择时保持选择模式。
- 未明确要求不主动 commit / push；改动前先对齐相邻文件习惯，新功能先读 [agent-rules/](agent-rules/) 中对应分类的目录与分层细则判断落点。
- 功能分支按要求合并到 main 并推送成功后，删除该分支（本地与远端），合并未完成或失败时保留。
- 现阶段默认不做向后兼容：调整存储键、配置结构、DTO、IPC 命令时不写旧数据读取、迁移或回退逻辑，旧数据直接忽略并回落默认值；确需兼容时先询问。

## 注释约定

- 注释只写「为什么」不写「是什么」，显而易见的不写。
- 业务函数补基本说明注释（职责、入参/返回要点）。
- 防回归注释只写在真实修错的行上，新增代码不写「勿再踩」类表述。

## 编码硬约束

改代码时先遵守下面这些短约定。写法和示例仍在 [agent-rules/](agent-rules/)，对应改动时再读全文。

### 前端

- 组件私有样式用与组件同名的 `Xxx.module.css`，类名 camelCase。项目内组件的样式由该组件自己定义；调用方不通过 `className` / `style` 改它的外观，需要占位时在外层容器上写布局。
- 颜色、间距、字号、字重、圆角用 `--app-*`（或已有全局变量），不写死相近数值。`0`、`1px` 描边、百分比和关键字可以直接写。
- 悬停提示用 antd `Tooltip`。不给原生元素，以及会把属性透传到 DOM 的组件（如 `Button`、`Typography.*`）加 `title`。`Modal`、`Popconfirm`、`Tooltip`、`Card` 的 `title` 是标题或内容，照常使用。
- `message`、`modal`、`notification` 走 `App.useApp()`，禁止从 `antd` 静态调用。
- 支持 `placeholder` 的输入和选择控件必须写占位；没有更具体文案时，输入用「请输入」，选择用「请选择」。
- 只有 `icon`、没有文案的 `Button` 默认 `shape="circle"`。
- 按行展示数据用 `Listy`，不用已废弃的 `List`。
- antd 已能用 props 或 token 表达的外观，不要再用 CSS 重复覆盖。布局优先用 `Flex`、`Space`、`Row` / `Col`，不先手写一套 `display: flex`。
- 页面收集字段用 antd `Form`。挂在按钮上的二次确认用 `Popconfirm`。
- 前端组件不直接 `invoke`，一律经 `src/lib/api`。

### 后端

- 单向依赖：`commands → services → db`。命令层只做参数接收与转发，不写 SQL。
- IPC 不直接返回 DB 实体，经 `dto` 映射。
- `src/lib/api/bindings/` 与 `src/constants/generated/` 是生成产物，禁止手改。
- 不能在全部桌面平台同等生效的能力：用户主动触发且当前平台不支持时，返回可读错误并由前端 `message` 提示。

## 细则规则

- 每次会话都必须生效的约定写在本文件，含上面的编码硬约束。组件选择、样式示例、目录分层、同步、本机设置、平台差异与审查展示等细则放在 [agent-rules/](agent-rules/)，按分类存放，默认按需读取。正文默认写可复用约定；只有规则必须绑定本仓库时，才写仓库路径、业务组件名或本项目文件。候选范围只写在各规则 frontmatter 的 `paths` 里；[agent-rules/review/](agent-rules/review/) 下的规则可不写 `paths`，按下面的主动读取句触发。
- [agent-rules/AGENTS.md](agent-rules/AGENTS.md) 是嵌套说明，不会随会话自动加载。通常要等读取了 [agent-rules/](agent-rules/) 下的文件才会附上；只改 `src/` 里的 tsx，一般不会自动带上。
- **何时主动读取**：动手改前端、后端、同步、本机设置或壳层，写或改 UI，处理依赖组件选择的审查意见，准备跑项目命令，处理依赖下载卡住，或向用户展示 Bugbot / 同类审查结果前，必须主动读取 [agent-rules/AGENTS.md](agent-rules/AGENTS.md)，再按其中说明筛选。展示审查结果前还须读取 [agent-rules/review/bugbot-zh.md](agent-rules/review/bugbot-zh.md)。改代码时同时遵守上面的编码硬约束。
- 已读取的规则（含 [agent-rules/AGENTS.md](agent-rules/AGENTS.md)）全文仍在上下文中时直接沿用，不重复读取；已知文件在读取后有改动，或长对话被摘要后原文已不在时，若还要继续改上述范围，需要重新读取。
- 改 `agent-rules/` 里已被收成硬约束的条目时，同步改本文件对应短句，避免两边不一致。

## 测试约定

- 除非用户明确允许，测试（含手动验证）一律不得使用真实 API Key，也不得发起会产生费用的真实请求；出站 HTTP 用本地 mock（如 `wiremock`），不打真实接口。
- 同理，测试不读写系统凭据库（`keyring`）里的真实条目；涉及凭据的分支只测凭据库访问之前的参数校验。

## 提交约定

- 采用 Conventional Commits，描述用中文，格式 `<type>[scope]: <中文描述>`。
- 只写一行标题：不加 body，不罗列改了哪些文件、为何改。
- 提交前 husky 自动执行 lint-staged 与 commitlint，不要绕过钩子。
- lint-staged 会对暂存的前端文件自动运行相关测试（`vitest related`）；Rust 测试由 CI 与手动 `cargo test` 执行，不进提交钩子。
