---
description: antd Button：标记操作命令并响应用户点击。一个操作区只放一个主按钮；添加用虚线按钮；跳转用链接按钮。
paths:
  - 'src/**/*.tsx'
---

# Button

## 本项目约定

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
