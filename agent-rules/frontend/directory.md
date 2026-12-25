---
description: 新增、搬迁或判断前端模块落点时读取
paths:
  - 'src/**'
---

# 前端目录

```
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
  …/hooks/               就近 colocation：组件或 feature 的 React 状态与行为编排
```
