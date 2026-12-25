---
description: 编码时颜色、间距、字号、字重、圆角等尽量用主题或全局变量，没有精确档就靠到最近已有档
alwaysApply: false
paths:
  - 'src/**/*.css'
  - 'src/**/*.{ts,tsx}'
---

# 尽量使用变量

写样式和组件外观时，先找已有变量，不要写死与 token 等价或相近的数值。主题相关的用 antd 生成的 `--app-*`（明暗切换、改主题 token 时自动跟随）；布局专用的用全局样式里的变量。主题种子、全局变量定义处可以写数值，业务代码只引用。

覆盖范围包括 CSS Modules、全局样式、行内 `style`，以及 `Flex` `gap`、`Row` `gutter`、`fontSize`、`fontWeight` 这类外观数值。

```css
.brand {
  color: var(--app-color-text-base);
  border-radius: var(--app-border-radius-lg);
  font-size: var(--app-font-size-lg);
  font-weight: var(--app-font-weight-strong);
  padding: var(--app-padding-xs) var(--app-padding-sm);
}
```

```tsx
<Flex gap="var(--app-margin-xs)">
  <span style={{ fontSize: 'var(--app-font-size-sm)' }}>说明</span>
</Flex>
```

不要写死：

```css
/* ❌ */
.panel {
  color: #0a0a0a;
  border-radius: 12px;
  font-size: 15px;
  font-weight: 600;
  padding: 16px;
}
```

```tsx
/* ❌ */
<Flex gap={10} />
```

- 有精确档就用该变量；没有精确档就靠到最近的已有档，不要为了贴近旧稿保留魔法数。
- 按语义选档：同类元素共用同一档。等距时标题、强调往大一档，说明、辅助往小一档。
- 字重只有常规与强调两档：强调用 `--app-font-weight-strong`，常规用 `normal`。
- 找不到合适档、又确实需要新档时先问；新增的全局复用值放主题 token 或全局样式变量。
- `0`、`1px` 描边、百分比、关键字（`normal` / `inherit` / `auto`）、组件自身固定尺寸（如图标框宽高）可以直接写。
