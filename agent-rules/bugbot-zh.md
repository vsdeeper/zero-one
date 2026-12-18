---
description: Bugbot / 代码审查 findings 面向用户时用中文汇总
alwaysApply: true
---

# Bugbot 中文汇总

向用户展示 Bugbot（`/review-bugbot`）或同类审查结果时，**Finding 正文与表头用中文**；不要原样贴英文摘要。

表头建议：

| 严重程度 | 位置 (file:line) | 问题 |
| -------- | ---------------- | ---- |

- `严重程度` 可用 `High` / `Medium` / `Low`（与工具输出对齐），或写成 `高` / `中` / `低`；同一轮内保持一致。
- `位置` 保持 `file:line`，路径不翻译。
- `问题` 用简洁中文说明现象、触发条件与影响；可保留关键符号/函数名。
