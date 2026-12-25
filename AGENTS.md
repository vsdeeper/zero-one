# AGENTS.md

本文件为 AI 编码助手提供本项目的工作约定。Claude Code 等工具通过 `CLAUDE.md` 以 `@AGENTS.md` 方式导入本文件。

## 项目简介

Tauri v2 桌面应用，Rust 负责后端能力（IPC、HTTP、数据库），React 负责界面，SQLite 嵌入式存储。

## 技术栈

- **桌面框架**：Tauri v2
- **前端**：React 19 + TypeScript + Vite 8 + Ant Design 6 + TanStack Query 5
- **后端**：Rust 2021（工具链版本固定在 `src-tauri/rust-toolchain.toml`，本地与 CI 共用，需 rustup），sqlx（运行时查询）、reqwest（rustls）、tauri-plugin-store、ts-rs
- **数据库**：嵌入式 SQLite（WAL），默认在用户数据根 `.zeroone` 下的 `data/` 可同步工作区，无外部服务
- **工程质量**：Oxlint + Prettier + husky + lint-staged + commitlint，GitHub Actions CI

## 工作方式

- 对话、代码注释、提交说明默认使用中文简体。
- 拿不准或存在冲突时先询问再改，不擅自替用户决定；需要确认选择时保持选择模式。
- 未明确要求不主动 commit / push；改动前先对齐相邻文件习惯，新功能先按本文件的目录与分层约定判断落点。
- 功能分支按要求合并到 main 并推送成功后，删除该分支（本地与远端），合并未完成或失败时保留。
- 项目处于骨架阶段，默认不做向后兼容：调整存储键、配置结构、DTO、IPC 命令时不写旧数据读取、迁移或回退逻辑，旧数据直接忽略并回落默认值；确需兼容时先询问。
- 功能若不能在全部目标桌面平台（Windows / macOS / Linux）同等生效：须在设置或功能入口写清支持范围；并写入根目录 `docs/应用平台差异说明.md`（不另拆散落文件）。
- **用户主动触发**的能力在不支持平台被调用时，须返回可读错误并由前端 `message` 提示，禁止静默失败。
- **自动降级**的外观能力（如标题栏配色）可不弹错误，但仍须在相关设置处说明，并写入 `docs/应用平台差异说明.md`。
- Rust / Tauri 依赖须按实际平台需要声明：仅桌面（或仅某 OS）需要的 crate，用 Cargo `target.'cfg(...)'.dependencies` 限定，避免编进不需要的平台、增大移动端等包体；注册侧仍配合 `#[cfg(desktop)]` / OS cfg。
- **依赖下载卡住**：仓库不提交国内镜像（避免 CI 国外 runner 被迫走国内源）。本机 `cargo` / `rustup` / `pnpm` 拉包或装工具链若长时间无进度、`.partial` 为 0 字节或反复超时，应立刻中止，在**当前 shell 临时**换镜像重试，不要干等；成功后不必把镜像写进项目。常用临时手段：
  - rustup：`$env:RUSTUP_DIST_SERVER="https://rsproxy.cn"; $env:RUSTUP_UPDATE_ROOT="https://rsproxy.cn/rustup"`（备选 USTC：`https://mirrors.ustc.edu.cn/rust-static` 与同前缀 `/rustup`）
  - Cargo crates：本机可用 `crm`（`crm use rsproxy` / `crm best sparse-download`），或仅当前进程设镜像相关环境 / 用户级 `~/.cargo/config.toml`；勿改仓库内 `src-tauri/.cargo/config.toml` 的 registry
  - pnpm/npm：当前会话 `npm config set registry https://registry.npmmirror.com`（或本机已装的 `nrm use taobao`）；勿新增项目根 `.npmrc` 的 registry

## 目录结构

```
docs/                     非全平台能力说明（集中在 应用平台差异说明.md）
src/                      前端源码
  features/               功能页：一个页面模块一个目录（overview / agent），页面与 hooks、页面私有组件 colocation
  components/             跨功能共享组件（theme、startup、color-picker、model-providers、Providers、布局外壳）
  lib/
    api/                  类型化 IPC 封装；bindings/ 为 ts-rs 生成，禁止手改
    query/                TanStack Query Client
    design-tokens/        主题 token 与组件定制入口
    store/                tauri-plugin-store 封装；keys.ts 集中 settings.json 顶层键
  types/                  跨模块共享的类型（如主题模式）
  constants/              跨模块共享的常量；generated/ 为 Rust 常量与默认值生成，禁止手改
  utils/                  跨模块共享的纯函数（如日期格式化与 dayjs 全局注册）
  …/hooks/               就近 colocation：组件或 feature 的 React 状态与行为编排（见下「hooks/」）
src-tauri/src/            Rust 后端源码
  commands/               Tauri 命令，仅做参数接收与转发
  services/               领域服务：业务编排与校验；sync/ 为同步编排（push/pull/镜像/快照/串行闸门）
  db/                     连接管理、连接池、迁移、库文件只读检查、实体与仓储
  dto/                    跨 IPC 边界 DTO，与 DB 实体解耦（sync / health / startup / tools / hotkeys）
  shell/                  桌面壳层：与 OS / Tauri 插件接线（非领域服务）
    system_tray.rs        系统托盘：图标生命周期、关闭到托盘、启动显隐、取色菜单项
    color_picker.rs       屏幕取色：全局快捷键、Windows 取样与剪贴板（仅 Windows 吸色）
    title_bar.rs          标题栏：仅 Windows 11 经 DWM 设底色/文字色；Win10 保持系统亮/暗；非 Windows no-op；配色来自 `design-tokens` 的 `titleBarColors`
    autostart.rs          开机自启：按设置同步系统自启状态
  app_info.rs             应用级常量（应用名），窗口标题、托盘与前端品牌区共用
  settings.rs             settings.json 只读访问：启动时读取 startup / tools / hotkeys
  http/                   reqwest 客户端封装
  error/ state/           统一错误、托管状态
```

## 分层与依赖规则

- 后端单向依赖：`commands → services → db`，命令层不得直接写 SQL 或跨层调用；文件同步这类编排同样属于 services（`services/sync/`），不新增与 `db` 平级的顶层。
- 前端组件不得裸调 `invoke`，一律经 `src/lib/api` 的类型化封装。
- 路径别名：`@` 指向 `src`，唯一来源是 `vite.shared.ts`；`tsconfig.app.json` 的 paths 需同步。
- 禁止循环依赖，由 Oxlint `import/no-cycle` 强制。
- 路由：当前用 `MenuKey` → 页面映射（`App.tsx` 的 `PAGES`）即够，不引入路由库；后续确需扩展时统一用 TanStack Router（与 TanStack Query 共用 `queryClient`），不引入 react-router。
- DB 实体不直接跨 IPC 返回，必须经 `dto` 层映射；`dto` 只依赖 serde/ts-rs，映射逻辑放 service。
- `features` 定义为功能页：页面级模块放 `features/<page>/`，页面私有组件与 hook 随页面就近放置；跨页复用才上提到 `components`/`lib`。
- 横切内核（`lib`、`components`）不得依赖 `features`，也不得在功能之间横向 import；由 Oxlint `no-restricted-imports` 强制。
- 全局共享层 `src/types`、`src/constants`、`src/utils` 位于最底层：只收录被两个以上模块（跨 `features` / `components` / `lib`）共用的类型、常量与纯函数，模块私有的仍就近放各自的 `types.ts` / `constants.ts` / `utils.ts`；`utils` 只放无 IO、无 React 的函数，带 Tauri 或存储副作用的封装放 `lib`。三者只能引用第三方库、`@/lib/api/bindings` 与彼此，不得引用 `components` / `features` / 其他 `lib`，由 Oxlint `no-restricted-imports` 强制；不建 `index.ts` 桶导出，按文件引用（如 `@/constants/app`）。

## 代码组织约定

- 一个公开组件一个目录（PascalCase），测试、样式、子文件就近 colocation；仅单文件且无样式时可平铺。
- 带样式的组件统一走「三件套」目录：`Xxx/Xxx.tsx`（实现）、`Xxx/Xxx.module.css`（私有样式）、`Xxx/index.ts`（桶导出）。
- 模块根组件直接放模块根目录、与模块级 `index.ts` 同级，不再额外套一层文件夹；子组件各自文件夹化。
- 目录层级须体现引用关系：仅被单一父组件使用的，放在该父组件的 `components/` 下；被同层多个组件引用时，上提到共同父级的 `components/`；跨模块复用才上提到 `src/components` / `lib` 等。
- **禁止同级交叉引用**。以组件目录为归属单元：目录内的实现、样式、`index.ts`、`types.ts`、`utils.ts`、`constants.ts`、`hooks/`，以及该目录 `components/` 下的子组件，都归属于这个组件。
  - 允许的引用方向：引用本组件目录内的文件；向下引用本组件 `components/` 下的子组件，以及直接放在本组件目录下的子组件；向上引用祖先目录中的 `hooks/`、`types.ts`、`utils.ts`、`constants.ts`，以及祖先 `components/` 下供多个组件共用的共享组件；引用同一 `components/` 下供多个同级组件共用的共享组件；引用 `src/components`、`src/lib`、`src/types`、`src/constants`、`src/utils` 等项目级共享层，并遵守这些层已有的依赖限制。
  - 同一 `components/` 目录下的组件互为同级。除引用其中供多个同级组件共用的共享组件外，禁止互相 import。先向上、再进入祖先 `components/` 下另一个组件目录的引用，同样属于交叉引用；该目录下供多个组件共用的共享组件除外。
  - 约束覆盖组件实现、类型、样式、常量和工具函数，`import type` 与样式模块引用也在内；经 `index.ts` 转出后再引用，按最终指向的文件判断。
  - 只被一个组件使用的依赖，嵌套进该组件的 `components/`；被同层多个组件使用的依赖，上提到共同父级的 `components/`。
  - 测试文件（`*.test.ts`、`*.test.tsx`）豁免，可以为断言读取其他组件内部的样式等文件。
- 样式统一用 CSS Modules（`*.module.css`，Vite 原生支持），组件内 `import styles from './Xxx.module.css'` 引用；`global.css` 只保留全局 reset 与 `--app-*` 变量，页面骨架样式放各自模块。
- 主文件不内联子组件、常量或 Hook，分别拆到子目录、`constants.ts`、`hooks/`。
- 组件代码（`*.tsx`）中不定义纯函数和类型（含组件 Props）：纯函数放到同级 `utils.ts`，类型放到同级 `types.ts`；被多个组件共用时，上提到共同父级的 `utils.ts` / `types.ts`。
- `types` 与 `constants` 分离：类型只放 types，运行时值放 constants。
- **`hooks/`**：存放依赖 React 的状态与行为编排（本地 state、effect、表单实例、query/mutation、对 `lib/api` / store 的组装），把可复用或过重的逻辑从视图拆出，组件主文件以 JSX 为主。不放纯函数（归 `utils`）、不放 IPC/存储封装（归 `lib`）、不负责渲染。命名 `useXxx`；有实际 hook 文件才建目录，不为空目录占位。落点按「就近上提」：仅服务单一组件 → 该组件下 `hooks/`；同 feature 多组件共用 → `features/<page>/hooks/`；跨模块共享 → 上提到对应共享模块（可平铺 `use-xxx.ts`，不必硬套 `hooks/`）。
- 避免单文件多职责，也不过度抽象。单文件混入多个可独立命名的 UI 单元，或编排逻辑与大块表单/列表 JSX 缠在一起时，按职责拆到同目录 `components/`、`hooks/`；行数只作信号（常见超过约 250–300 行就该审视），不要为凑行数硬拆。

## 注释约定

- 注释只写「为什么」不写「是什么」，显而易见的不写。
- 业务函数补基本说明注释（职责、入参/返回要点）。
- 防回归注释只写在真实修错的行上，新增代码不写「勿再踩」类表述。

## 细则规则

- 细则写在 `agent-rules/`，源文件带 frontmatter（`description`、`alwaysApply`、`paths`）；路径规则与 `alwaysApply` 规则都放这里。
- `agent-rules` 正文写跨项目可复用的约定：不写仓库路径、业务组件名，也不把规则绑死在只属于当前项目的文件上。候选范围只写在 frontmatter 的 `paths` 里。
- **按需加载**：动手改某个文件前，先用下表的 paths 筛出候选规则，再根据 `description` / 要点和本次改动决定读哪些全文，然后开始写。与本次改动无关的候选不必读全文；相关规则不要凭记忆或只看摘要。拿不准某条是否相关时读全文。一次改动跨多个路径时，先合并候选再筛选。
- `pnpm install`（`prepare`）会生成 `.cursor/rules/` 与 `.claude/rules/`；改完源规则也可手动 `pnpm rules:render`。两套产物不进版本库、禁止手改。
- `pnpm rules:check` 仅校验本机已生成产物与源一致；`pnpm test` 会实际跑一遍写出，确认源文件可解析。
- 下表是规则镜像：paths 用来筛候选，要点用来判断是否与本次改动相关。增删规则或改 paths 时必须同步更新：

| 规则源文件               | 候选路径                                   | 要点                                                                                                                                              |
| ------------------------ | ------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `bugbot-zh.md`           | 始终生效                                   | Bugbot / 审查 findings 面向用户时用中文汇总                                                                                                       |
| `antd-app-hooks.md`      | `src/**/*.{ts,tsx}`                        | Popconfirm 二次确认、`App.useApp()`、禁止静态 message/modal                                                                                       |
| `antd-button.md`         | `src/**/*.tsx`                             | 纯图标 Button 默认 `shape="circle"`                                                                                                               |
| `antd-deprecations.md`   | `src/**/*.tsx`                             | antd 弃用 API 与控制台警告索引（`labelAlign` / `maskClosable` / `List`），出现新警告须修并补表                                                    |
| `antd-flex.md`           | `src/**/*.tsx`、`src/**/*.module.css`      | flex 布局用 antd Flex 组件，不手写 `display:flex`                                                                                                 |
| `antd-form.md`           | `src/**/*.tsx`、`src/**/*.module.css`      | antd Form；支持 placeholder 必写占位；多行/数字（默认安全整数上限）/说明（用户语言）/开关左右/标签行操作                                          |
| `antd-list.md`           | `src/**/*.tsx`                             | 列表用 `Listy`，禁用已废弃的 `List`                                                                                                               |
| `antd-modal.md`          | `src/**/*.tsx`、`src/**/*.module.css`      | `mask.closable`、框内滚动用 `--modal-body-max-height`                                                                                             |
| `antd-select.md`         | `src/**/*.tsx`                             | Select `allowClear`                                                                                                                               |
| `antd-style-override.md` | `src/**/*.tsx`、`src/**/*.module.css`      | 优先组件属性禁冗余样式；勿硬盖已声明 padding；间距写自有内容层                                                                                    |
| `antd-table.md`          | `src/**/*.tsx`                             | middle 尺寸、link 行操作                                                                                                                          |
| `modal-actions.md`       | `src/**/*.tsx`                             | 弹窗按钮纯文字                                                                                                                                    |
| `css-modules.md`         | `src/**/*.module.css`、`src/**/*.{ts,tsx}` | CSS Modules 引用方式、组件样式由组件自己定义且不由调用方从外部控制、按场景用已有变量不写死数值、`:global` 覆盖边界                                |
| `design-tokens.md`       | `src/**/*.css`、`src/**/*.{ts,tsx}`        | 编码时颜色、间距、字号、字重、圆角等尽量用主题或全局变量，没有精确档就靠到最近已有档                                                              |
| `scrollbar.md`           | `src/**/*.css`、`src/**/*.{ts,tsx}`        | 自定义滚动条集中写在全局样式；Chromium 须先 unset `scrollbar-width`/`scrollbar-color`，并去掉 Windows 箭头；Shadow DOM 内滚动要单独注入同一套规则 |

- 上表之外的目录（`src-tauri/**`、`scripts/**` 等）没有路径规则，直接回落到本文件的通用约定。

## 常用命令

```bash
# 前端
pnpm dev                 # Tauri 开发模式
pnpm build:web           # 前端生产构建
pnpm typecheck           # TS 类型检查
pnpm lint                # Oxlint
pnpm format:check        # Prettier 检查
pnpm test                # 前端测试
pnpm test:coverage       # 覆盖率（全局门槛：语句/函数/行 80、分支 70；components / features / lib / utils 另有目录门槛，见 vitest.config.ts）
pnpm rules:render        # 从 agent-rules 生成本机 .cursor/.claude 规则
pnpm rules:check         # 校验本机生成产物与源一致

# 数据库：嵌入式 SQLite，无需启动服务

# Rust（在 src-tauri 下）
cargo check
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
cargo test               # 同时生成 ts-rs 绑定到 src/lib/api/bindings、常量到 src/constants/generated
cargo cov                # 覆盖率，与 CI 同参数（需 rustup 的 llvm-tools-preview 与 cargo-llvm-cov；别名在 .cargo/config.toml，排除 shell / commands / 入口文件后行覆盖率门槛 85）
```

## 本机设置

- 应用数据根（`app_data_dir`）只放本机私有文件：`settings.json`、`sync.json`、`workspaces.json`、窗口状态等。用户数据根为家目录下的 `.zeroone`（Windows `%USERPROFILE%\.zeroone\`，macOS / Linux `~/.zeroone/`）；可同步内容在其下的 `data/`（主库 `app.db` 与 `assets/` 对话资源）。默认工作区文件在 `.zeroone/workspaces/default/`，不同步。macOS / Linux 上 `.zeroone` 默认隐藏。
- `workspaces.json` 只由 Rust 写入，记录用户工作区 id 到本机路径的映射；默认工作区路径由本机 `.zeroone/workspaces/default/` 直接算出，不写入该文件。文件不存在视为空映射；读失败或 JSON 不合法时返回错误并保留原文件，禁止按空映射写回。工作区登记（id、名称、类型）在 `app.db`，不含本机绝对路径。登记与路径映射须一起成功：`workspaces.json` 写入失败时回滚刚改过的主库登记。
- 本机 UI 偏好存放在应用数据根的 `settings.json`（tauri-plugin-store），顶层键扁平、与设置侧栏无嵌套对应：`appearance`（`themeMode`）、`startup`（`autostart` / `closeToTray` / `startInTray`）、`tools`（`colorPicker`）、`hotkeys`（`colorPicker`）、`providers`（供应商元数据 `items`，不含 API Key）；顶层键集中在 `src/lib/store/keys.ts`，分组内局部更新用 `patchSetting`。侧栏「通用设置 / 模型」仅为视图聚合。
- `settings.json` 只由前端写入；Rust 启动时经 `settings.rs` 只读 `startup` / `tools` / `hotkeys`，变更经 `apply_startup_prefs` / `apply_color_picker_prefs` 下发。`providers` 仅前端读写。文件名与 startup/tools/hotkeys 键名以 Rust 为唯一来源，`cargo test` 生成 `src/constants/generated/settingsConstants.ts` 供前端引用。
- 供应商 API Key 存系统凭据库（Rust `keyring`，须开平台 feature），不进 `settings.json`；前端仅 set/has/delete，用 Key 的请求由 Rust 代发（「获取可用模型」可传表单未保存的临时 Key）。元数据 store 在 `src/components/model-providers/`（避免与根级 `Providers.tsx` 撞名）。
- 主题、启动偏好、取色与模型供应商元数据在 `Providers` 中经 `hydrateSettings` 统一读盘，重复触发只执行一次。
- 开机自启以 `startup.autostart` 为准，由 Rust（`shell/autostart.rs`）在启动与设置变更时同步到系统，系统状态已一致时不写；debug 构建跳过，避免开发版被注册自启。
- `startup` / `tools` / `hotkeys` 默认值只在对应 Rust DTO 的 `Default` 定义，`cargo test` 生成 `startupPrefsDefault.ts` / `toolsPrefsDefault.ts` / `hotkeysPrefsDefault.ts`；读不到或结构不合法时回落默认值。
- `sync.json` 由 Rust 写入且换库时要关池，与 `settings.json` 分文件，保持每个文件单一写入方。`workspaces.json` 同样只由 Rust 写入。

## 数据同步

- 同步只在工作台「数据同步」卡片触发，经 IPC 命令（`sync_push` / `sync_pull` / `sync_preview`）调用后端；路径解析与主应用共用 `db::paths::resolve_paths`（`app_dir` + `user_dir`，`data_dir` 在用户数据根下），同步编排在 `services::sync`。
- 同步状态统一存放在应用数据根的 `sync.json`（持久化结构 `services::sync::data::SyncData`，跨 IPC 用 `dto::sync::SyncDataDto`）：云盘目录 `remoteDataDir` + 最近一次同步的方向、结果、时间、快照名、schema 版本与错误信息，以及同步基准 `baseline`（最近一次成功同步后的云盘最新快照名与本地库修改时间；失败不覆盖，换云盘目录时清空）；`sync.json` 用临时文件 + rename 原子写。
- 同步预览按基准判断上次成功同步后哪一侧有改动：云盘最新快照不是基准快照即云盘有改动（其他设备推送过），本地库修改时间（主库与非空 WAL 的较大值）晚于基准即本机有改动；无基准时不下结论。不比较两侧时间先后：快照名时间是推送时刻，本地库时间是数据写入时刻，两者不可比，也不改写任何文件的修改时间。记录基准前先 `wal_checkpoint(TRUNCATE)`，避免之后关库合并 WAL 推动主库修改时间被误判为本机改动。
- `sync.json` 是本机私有文件、不上云盘（云盘路径因机器而异）；云端快照的 schema 版本只从快照文件本身读取，不另建云端清单。
- 云盘目录校验：绝对路径、非磁盘根目录、与应用数据根及用户数据根均互不包含；首次选定时必须是空文件夹并写入标记 `.app-sync`，已带标记的目录（如换电脑后指向已有同步目录）直接复用，含本应用快照但无标记的目录（之前同步过）补写标记。push/pull 只对带标记的目录镜像，缺标记直接拒绝，避免误选目录后被镜像删除。
- 同步只镜像本地 `data/` 与云盘根：资源文件（含 `assets/`）递归镜像（目标多余项删除）；应用数据根的本机文件与 `.zeroone` 下 `data/` 以外的内容默认不同步。`data/` / 云盘根内的受管项仅含库管道产物（主库及其副档、`app.db.bak` / `.partial` / `.snapshot`）、云盘快照及其副档、`.app-sync`，镜像时两侧跳过。
- push 用 `VACUUM INTO` 在本地 `data/` 生成一致快照 `app.db.snapshot`（含 WAL 中未合并的数据，推送期间写入不会撕裂快照），并转为 WAL 日志模式与主库一致（换库后首次连接无需改写文件头）；再镜像 `data/`，把快照直接复制为云盘 `app-YYYYMMDD-HHmmss.db`（系统本地时间，即推送时间，界面按文件名时间原样显示；不覆盖、同一秒冲突带序号；不用临时名 + rename，云盘客户端会把瞬间消失的临时文件记成上传失败，半截快照由拉取前的 quick_check 拦下），云盘只保留最近 3 份；成功时记录本次 schema 版本。
- pull 先把最新快照复制为本地 `data/app.db.partial`，以只读 + immutable 打开检查 `PRAGMA quick_check` 与 schema 版本（高于本应用迁移集合的最高版本直接拒绝），校验不通过时本地库完全不动；通过后把本机库备份为 `data/app.db.bak`（连接可用时用 `VACUUM INTO`），关闭连接池释放 Windows 文件占用，镜像云盘文件到 `data/`，清理残留 `-wal`/`-shm` 后 rename 替换本地库，最后确保重连并重建默认工作区登记与目录；失败信息带备份路径，可手工回滚。拉取从开始到重连结束处于换库窗口：关池后禁止工作区、启动连接与后台重连重新打开主库（仅同步编排可用换库专用重连）；新的对话、工作区列表/增删改与打开路径返回可读错误。拉取在关池前持有工作区锁，等正在进行的登记结束后再换库。有 agent 轮次正在运行（含启动尚未登记完成）时拒绝拉取。主库已替换后若重连、补登记或落盘失败，仍须把失败写入 `sync.json`，错误信息带备份路径。重连失败时须清掉默认工作区就绪标记，后续连库再补登记。默认工作区补登记须在 checkpoint 与写入同步基准之前完成，避免刚拉完就被预览判为本机有改动。拉取失败后前端须刷新依赖库内容的查询，因为主库可能已被替换。
- 同步涉及云盘目录的文件 IO 都经 `spawn_blocking` 在阻塞线程池执行，避免云盘占位符按需下载卡住 async worker。
- 成功与失败都写回 `sync.json`，失败再把原错误返回前端提示；push/pull 由 `AppState.sync_guard` 串行化，避免关池与换库被并发触发；关窗、托盘退出等所有退出路径在 `RunEvent::ExitRequested` 中等待同步闸门释放后再退出。

## 共享类型

- Rust DTO 用 `ts-rs` 生成 TS 类型，`cargo test` 时写入 `src/lib/api/bindings/`；枚举也必须在 `#[ts(export_to = ...)]` 指向同一目录，禁止再生成 `src-tauri/bindings/`。
- `bindings/` 只放 ts-rs 生成的类型；Rust 侧常量与默认值经测试（`codegen::write_generated_constants`）生成到 `src/constants/generated/`（`settingsConstants`、`startupPrefsDefault`、`toolsPrefsDefault`、`hotkeysPrefsDefault`、`syncConstants`、`appConstants`），同样禁止手改。
- 后端错误统一序列化为 `{ code, message }`，`code` 为 `ErrorCode` 枚举（生成 `ErrorCode.ts`）；前端 `call` 抛出 `IpcError`，界面可按 `error.code` 分支处理。
- 两个生成目录都已被 Prettier/Oxlint 忽略；CI 会校验两处无漂移，改 DTO 或被导出的 Rust 常量后必须重新生成并提交。
- 窗口标题、托盘提示与前端品牌区的应用名只在 `app_info.rs` 定义；窗口标题在 `setup` 中设置，`tauri.conf.json` 不写 `title`。

## 测试约定

- 除非用户明确允许，测试（含手动验证）一律不得使用真实 API Key，也不得发起会产生费用的真实请求；出站 HTTP 用本地 mock（如 `wiremock`），不打真实接口。
- 同理，测试不读写系统凭据库（`keyring`）里的真实条目；涉及凭据的分支只测凭据库访问之前的参数校验。

## 提交约定

- 采用 Conventional Commits，描述用中文，格式 `<type>[scope]: <中文描述>`。
- 只写一行标题：不加 body，不罗列改了哪些文件、为何改。
- 提交前 husky 自动执行 lint-staged 与 commitlint，不要绕过钩子。
- lint-staged 会对暂存的前端文件自动运行相关测试（`vitest related`）；Rust 测试由 CI 与手动 `cargo test` 执行，不进提交钩子。
