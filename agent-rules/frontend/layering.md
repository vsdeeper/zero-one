---
description: 改前端分层、IPC 调用、路径别名、路由或共享层引用时读取
paths:
  - 'src/**'
  - 'vite.shared.ts'
  - 'tsconfig.app.json'
---

# 前端分层与依赖

- 前端组件不得裸调 `invoke`，一律经 `src/lib/api` 的类型化封装。
- 路径别名：`@` 指向 `src`，唯一来源是 `vite.shared.ts`；`tsconfig.app.json` 的 paths 需同步。
- 禁止循环依赖，由 Oxlint `import/no-cycle` 强制。
- 路由：当前用 `MenuKey` → 页面映射（`App.tsx` 的 `PAGES`）即够，不引入路由库；后续确需扩展时统一用 TanStack Router（与 TanStack Query 共用 `queryClient`），不引入 react-router。
- `features` 定义为功能页：页面级模块放 `features/<page>/`，页面私有组件与 hook 随页面就近放置；跨页复用才上提到 `components`/`lib`。
- 横切内核（`lib`、`components`）不得依赖 `features`，也不得在功能之间横向 import；由 Oxlint `no-restricted-imports` 强制。
- 全局共享层 `src/types`、`src/constants`、`src/utils` 位于最底层：只收录被两个以上模块（跨 `features` / `components` / `lib`）共用的类型、常量与纯函数，模块私有的仍就近放各自的 `types.ts` / `constants.ts` / `utils.ts`；`utils` 只放无 IO、无 React 的函数，带 Tauri 或存储副作用的封装放 `lib`。三者只能引用第三方库、`@/lib/api/bindings` 与彼此，不得引用 `components` / `features` / 其他 `lib`，由 Oxlint `no-restricted-imports` 强制；不建 `index.ts` 桶导出，按文件引用（如 `@/constants/app`）。
