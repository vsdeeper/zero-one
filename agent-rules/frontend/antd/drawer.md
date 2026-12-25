---
description: antd Drawer：从边缘滑出的附加面板，用户不必离开当前任务。必须立刻处理、打断流程的操作用 Modal。
paths:
  - 'src/**/*.tsx'
  - 'src/**/*.module.css'
---

# Drawer

## 本项目约定

点击遮罩是否关闭，写在 `mask` 上。提交或生成过程中要拦住关闭时，把 `closable` 设为 false。

```tsx
<Drawer mask={{ closable: !submitting }} onClose={onClose} />
```

内容可能高出视口、又要把标题和底部按钮留在视口里时，滚动放在内容区，不要让整页跟着滚。间距写在自有内容层，不要硬盖 antd 已声明的 padding。

footer（以及 `extra`）里的操作按钮默认纯文字，不加 `icon`，如「取消」「保存」「编辑」「删除」。主操作用 `type="primary"`，危险操作用 `danger`。

```tsx
<Flex justify="flex-end" gap="var(--app-margin-xs)">
  <Button onClick={onCancel}>取消</Button>
  <Button type="primary" onClick={onSave}>
    保存
  </Button>
</Flex>
```
