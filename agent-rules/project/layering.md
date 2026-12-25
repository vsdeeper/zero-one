---
description: 改后端分层、命令转发、DTO 映射或同步编排落点时读取
paths:
  - 'src-tauri/**'
---

# 后端分层与依赖

- 后端单向依赖：`commands → services → db`，命令层不得直接写 SQL 或跨层调用；文件同步这类编排同样属于 services（`services/sync/`），不新增与 `db` 平级的顶层。
- DB 实体不直接跨 IPC 返回，必须经 `dto` 层映射；`dto` 只依赖 serde/ts-rs，映射逻辑放 service。
