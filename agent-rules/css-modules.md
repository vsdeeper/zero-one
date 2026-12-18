---
description: 组件样式用 CSS Modules，颜色走 --app-* 变量，仅覆盖 antd 内部样式时才用 global 选择器
alwaysApply: false
paths:
  - 'src/**/*.module.css'
---

# CSS Modules

组件私有样式一律用与组件同名的 `Xxx.module.css`，与 `Xxx.tsx`、`index.ts` 放在同一组件目录。类名用 camelCase，组件内通过 `styles.xxx` 引用：

```tsx
import styles from './AppBrand.module.css';

export default function AppBrand() {
  return <div className={styles.brand}>...</div>;
}
```

## 颜色与主题变量

颜色、背景、边框、圆角、字号、阴影、间距等，先按场景找已有变量，不要写死数值：主题相关的引用 antd 生成的 `--app-*` 变量（明暗切换、改主题 token 时自动跟随），布局专用的引用 `src/styles/global.css` 里的变量。

```css
.brand {
  color: var(--app-color-text-base);
  border-inline-end: 1px solid var(--app-color-border-secondary);
  border-radius: var(--app-border-radius-lg);
  font-size: var(--app-font-size-sm);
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
}
```

- 按语义选档位：同类元素（卡片、面板、弹层内容块）共用同一档，例如块级容器圆角统一用 `--app-border-radius-lg`。
- 找不到合适的档位时，先问是否真需要新档位；确需新增的，全局复用的放主题 token 或 `global.css` 变量，不在单个模块里写魔法数。
- 1px 描边宽度、`0`、百分比、组件自身的固定尺寸（如图标框宽高）等不属于主题度量，可以直接写。

## global 选择器的使用边界

CSS Modules 默认局部作用域，类名编译后带哈希，不会污染全局。只有需要覆盖 antd 组件内部样式时才用 `:global`，并收窄在组件根类内部：

```css
.card :global(.ant-card-body) {
  padding: 16px;
}
```

不要在 `*.module.css` 里写 `body`、`#root` 等全局选择器或 reset 规则，全局内容统一放 `src/styles/global.css`。
