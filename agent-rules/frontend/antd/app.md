---
description: antd App：包裹应用，让 message、Modal、notification 吃到主题和 locale。
paths:
  - 'src/**/*.{ts,tsx}'
---

# App

## 本项目约定

组件与 Hook 里需要 `message` / `modal` / `notification` 时走 `App.useApp()`：

```ts
const { message, modal } = App.useApp();
message.warning('…');
```

**禁止**静态调用（吃不到动态主题，控制台告警）：

```ts
// ❌
import { Modal, message } from 'antd';
Modal.confirm({ ... });
message.warning('…');
```
