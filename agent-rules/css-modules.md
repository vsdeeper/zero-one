---
description: 组件样式用 CSS Modules，颜色与度量走 --app-* 变量，仅覆盖 antd 内部样式时才用 global 选择器；组件样式由组件自己定义，不由调用方从外部控制
alwaysApply: false
paths:
  - 'src/**/*.module.css'
  - 'src/**/*.{ts,tsx}'
---

# CSS Modules

组件私有样式一律用与组件同名的 `Xxx.module.css`，与 `Xxx.tsx`、`index.ts` 放在同一组件目录。类名用 camelCase，组件内通过 `styles.xxx` 引用：

```tsx
import styles from './Brand.module.css';

export default function Brand() {
  return <div className={styles.brand}>...</div>;
}
```

## 组件样式由组件自己定义

项目内组件自身的样式写在该组件目录下的 `Xxx.module.css` 中，并由组件内部引用。调用方不要通过 `className`、`style` 或其他样式属性从外部控制该组件的样式；组件也不要为了接收外部样式而声明这类属性。

```tsx
// ✅ 样式由 SummaryText 自己的样式模块定义
<SummaryText segments={content.summary} />
```

```tsx
// ❌ 调用方把样式传给子组件
<SummaryText segments={content.summary} className={styles.summary} />
```

调用方需要调整组件在布局中的位置、尺寸或间距时，在组件外层放置自己的容器，布局样式写在这个容器上。

在组件内部直接使用的 antd 组件和原生元素，属于该组件自己的内容，可以由该组件的样式模块设置样式。

## 颜色与主题变量

颜色、背景、边框、圆角、字号、字重、阴影、间距等，先按场景找已有变量，不要写死数值：主题相关的引用 antd 生成的 `--app-*` 变量（明暗切换、改主题 token 时自动跟随），布局专用的引用全局样式里的变量。没有精确档时靠到最近已有档。

```css
.brand {
  color: var(--app-color-text-base);
  border-inline-end: 1px solid var(--app-color-border-secondary);
  border-radius: var(--app-border-radius-lg);
  font-size: var(--app-font-size-sm);
  font-weight: var(--app-font-weight-strong);
  padding: var(--app-padding-xs) var(--app-padding-sm);
}
```

不要写死与 token 等价或相近的值：

```css
/* ❌ */
.panel {
  color: #0a0a0a;
  border-radius: 12px;
  font-size: 12px;
  font-weight: 600;
}
```

- 按语义选档位：同类元素（卡片、面板、弹层内容块）共用同一档，例如块级容器圆角统一用 `--app-border-radius-lg`。
- 找不到精确档时靠到最近已有档；确需新档时先问。新增的全局复用值放主题 token 或全局样式变量，不在单个模块里写魔法数。
- 1px 描边宽度、`0`、百分比、组件自身的固定尺寸（如图标框宽高）等不属于主题度量，可以直接写。

## global 选择器的使用边界

CSS Modules 默认局部作用域，类名编译后带哈希，不会污染全局。只有需要覆盖 antd 组件内部样式时才用 `:global`，并收窄在组件根类内部：

```css
.card :global(.ant-card-body) {
  padding: var(--app-padding);
}
```

不要在 `*.module.css` 里写 `body`、`#root` 等全局选择器或 reset 规则，全局内容统一放全局样式文件。
