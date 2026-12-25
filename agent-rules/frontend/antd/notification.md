---
description: antd Notification：内容较复杂、需要下一步行动，或系统主动推送的角落通知。轻量反馈用 Message；系统级桌面通知用 Ant Design X 的 Notification。
paths:
  - 'src/**/*.{ts,tsx}'
---

# Notification

## 本项目约定

禁止静态调用。必须通过 `App.useApp()` 取到的 `notification` 调用。写法见 `app.md`。
