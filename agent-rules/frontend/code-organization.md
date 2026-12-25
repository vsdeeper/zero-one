---
description: 新增或调整前端组件目录、引用关系、hooks、类型或文件拆分时读取
paths:
  - 'src/**/*.{ts,tsx}'
  - 'src/**/*.module.css'
---

# 前端代码组织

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
- 样式统一用 CSS Modules。
- 主文件不内联子组件、常量或 Hook，分别拆到子目录、`constants.ts`、`hooks/`。
- 组件代码（`*.tsx`）中不定义纯函数和类型（含组件 Props）：纯函数放到同级 `utils.ts`，类型放到同级 `types.ts`；被多个组件共用时，上提到共同父级的 `utils.ts` / `types.ts`。
- `types` 与 `constants` 分离：类型只放 types，运行时值放 constants。
- **`hooks/`**：存放依赖 React 的状态与行为编排（本地 state、effect、表单实例、query/mutation、对 `lib/api` / store 的组装），把可复用或过重的逻辑从视图拆出，组件主文件以 JSX 为主。不放纯函数（归 `utils`）、不放 IPC/存储封装（归 `lib`）、不负责渲染。命名 `useXxx`；有实际 hook 文件才建目录，不为空目录占位。落点按「就近上提」：仅服务单一组件 → 该组件下 `hooks/`；同 feature 多组件共用 → `features/<page>/hooks/`；跨模块共享 → 上提到对应共享模块（可平铺 `use-xxx.ts`，不必硬套 `hooks/`）。
- 避免单文件多职责，也不过度抽象。单文件混入多个可独立命名的 UI 单元，或编排逻辑与大块表单/列表 JSX 缠在一起时，按职责拆到同目录 `components/`、`hooks/`；行数只作信号（常见超过约 250–300 行就该审视），不要为凑行数硬拆。
