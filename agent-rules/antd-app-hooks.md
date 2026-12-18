---
description: 按钮确认和删除默认用 Popconfirm；message/modal 禁止静态调用
alwaysApply: false
paths:
  - 'src/**/*.{ts,tsx}'
---

# antd 反馈 API

挂在按钮或链接上的二次确认默认用 `Popconfirm` 包住触发按钮，不要先 `modal.confirm`。

```tsx
<Popconfirm
  title="重新运行会覆盖当前产出。确定继续？"
  okText="重新运行"
  cancelText="取消"
  onConfirm={onRerun}
>
  <Button type="primary">重新运行</Button>
</Popconfirm>
```

删除同样默认用 `Popconfirm`。确认按钮文案是「删除」，并标成危险操作。

```tsx
<Popconfirm
  title="确定删除这条记录？"
  okText="删除"
  cancelText="取消"
  okButtonProps={{ danger: true }}
  onConfirm={onDelete}
>
  <Button type="link" size="small" danger>
    删除
  </Button>
</Popconfirm>
```

按钮在表单里时不要用 `htmlType="submit"`，放到 `onConfirm` 里再提交，避免气泡出现前就提交。

`modal.confirm` 只留给确认不挂在某一个按钮上的情况，例如离开页面、流程中途、没有明确触发按钮。组件与 Hook 里需要 `message` / `modal` / `notification` 时走 `App.useApp()`：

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
