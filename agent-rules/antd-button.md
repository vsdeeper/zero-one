---
description: 纯图标 Button 默认 shape="circle"；带文字的按钮不加 circle
alwaysApply: false
paths:
  - 'src/**/*.tsx'
---

# 纯图标按钮

只有 `icon`、没有文案子节点的 `Button`，默认加 `shape="circle"`（删除、拖拽把手、设置等）。

```tsx
<Button type="text" size="small" shape="circle" danger icon={<DeleteOutlined />} />
```

不要用默认方形底：

```tsx
<Button type="text" size="small" danger icon={<DeleteOutlined />} />
```

带文字的按钮（含 `icon` + 文案）不加 `shape="circle"`：

```tsx
<Button type="dashed" icon={<PlusOutlined />}>
  添加模型
</Button>
```
