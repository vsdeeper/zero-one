---
description: Modal 和 Drawer 的操作按钮默认纯文字
alwaysApply: false
paths:
  - 'src/**/*.tsx'
---

# 弹窗操作按钮

Modal、Drawer 的 footer（以及 `extra`）里的操作按钮默认纯文字，不加 `icon`，如「取消」「保存」「编辑」「删除」。主操作用 `type="primary"`，危险操作用 `danger`。

```tsx
<Flex justify="flex-end" gap="var(--app-margin-xs)">
  <Button onClick={onCancel}>取消</Button>
  <Button type="primary" onClick={onSave}>
    保存
  </Button>
</Flex>
```
