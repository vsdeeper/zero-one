---
description: 跑前端开发、构建、检查、测试或覆盖率命令时读取
paths:
  - 'package.json'
  - 'vitest.config.ts'
---

# 前端常用命令

```bash
pnpm dev                 # Tauri 开发模式
pnpm build:web           # 前端生产构建
pnpm typecheck           # TS 类型检查
pnpm lint                # Oxlint
pnpm format:check        # Prettier 检查
pnpm test                # 前端测试
pnpm test:coverage       # 覆盖率（全局门槛：语句/函数/行 80、分支 70；components / features / lib / utils 另有目录门槛，见 vitest.config.ts）
```
