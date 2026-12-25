---
description: flex 布局优先用 antd Flex 组件，不手写 display:flex 布局
alwaysApply: false
paths:
  - 'src/**/*.tsx'
  - 'src/**/*.module.css'
---

# flex 布局

需要把子元素按行或列排列、控制对齐与间距时，优先复用 antd 布局组件。能做 flex 容器的地方用 `Flex`，能直接表达的用 `Space`、`Row` / `Col`、`Layout`，不要先在 CSS Modules 里手写一套 `display: flex`。

```tsx
<Flex align="center" justify="space-between" gap="var(--app-margin-xs)">
  <Typography.Text strong>标题</Typography.Text>
  <Button>操作</Button>
</Flex>
```

- 竖向用 `vertical`，换行用 `wrap`，撑满用 `style={{ width: '100%' }}`。
- 需要非 `div` 标签时用 `component`，例如 `<Flex component="span" align="center" justify="center">` 做图标方块。
- `Flex` 只负责容器；子项自身的 `flex: 1`、`min-width: 0`、固定宽高等伸缩约束仍写在 CSS Modules。
- 只有覆盖 antd 内部 DOM 的 `:global(...)` 选择器（如 `.sider :global(.ant-layout-sider-children)`）可以保留 CSS flex。

存量文件改到时顺手迁移，不单独为迁移扩大改动。不要在新代码里继续手写：

```css
/* ❌ */
.header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--app-margin-xs);
}
```
