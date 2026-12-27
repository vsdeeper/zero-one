---
description: 写前端组件、给元素或按钮加悬停提示时读取
paths:
  - 'src/**/*.tsx'
---

# 默认不加 title 属性

原生 HTML 的 `title` 属性会触发浏览器自带悬停提示，样式和触发行为不受应用控制。除非明确要求，不要给原生元素或会把属性透传到 DOM 的组件（如 `Button`、`Typography.*`）加 `title` 属性；需要悬停提示时用 antd `Tooltip`。

组件用于展示标题或内容的 `title` prop（如 `Modal`、`Popconfirm`、`Tooltip`、`Card`）不属于此限制，按各自组件规则正常使用。

```tsx
// ❌ 原生 title 属性
<Button shape="circle" icon={<ReloadOutlined />} title="刷新" />

// ✅ 需要悬停提示时用 Tooltip
<Tooltip title="刷新">
  <Button shape="circle" icon={<ReloadOutlined />} />
</Tooltip>
```
