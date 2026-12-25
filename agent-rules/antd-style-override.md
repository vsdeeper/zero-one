---
description: 优先用 antd 组件属性，勿用 Modules 硬盖已声明样式或重复表达 size/type 等；间距写自有内容层
alwaysApply: false
paths:
  - 'src/**/*.tsx'
  - 'src/**/*.module.css'
---

# antd 样式优先级

antd 6 用 CSS-in-JS 注入组件样式（如 Modal `bodyPadding: 0`），选择器权重通常压过 CSS Modules 挂在 `classNames` 上的类。给 `classNames.body` / `classNames.content` 写 `padding`、`margin` 等 **antd 已声明的属性**，经常看起来「写了没生效」。

## 优先用组件属性，禁止冗余样式

antd 组件已通过 props / token 表达的外观，**不要**再用 CSS Modules 重复写一遍。先查文档有没有对应属性，有就用属性；没有再考虑主题 token；最后才写私有样式。

常见应走属性、不要手写 CSS 的例子：

| 诉求           | 用属性 / token                                 | 不要写                             |
| -------------- | ---------------------------------------------- | ---------------------------------- |
| 按钮大小       | `Button` `size="large" \| "middle" \| "small"` | `height` / `padding` / `font-size` |
| 按钮占满一行   | `block`                                        | `width: 100%`                      |
| 纯图标按钮外形 | `shape="circle"`（见 antd-button）             | 自写 `border-radius: 50%`          |
| 危险操作       | `danger`                                       | 自写红色                           |
| 输入框尺寸     | `size`                                         | 自写高度                           |
| 统一圆角/字号  | 主题 token                                     | 每个按钮单独盖一遍                 |

```tsx
<Button type="dashed" block icon={<PlusOutlined />}>
  添加模型供应商
</Button>
```

不要这样：

```tsx
<Button type="dashed" block className={styles.add}>
  添加模型供应商
</Button>
```

```css
.add {
  height: 44px;
}
```

确需与默认 `size` 档位不同的特殊高度时，先问是否真有设计依据；有则优先主题 `components.Button` 等 token，避免单点魔法数。

## 间距与内边距

需要多出来的上下左右空隙时，包一层自己的容器，padding/margin 写在这层上，不要指望盖掉 antd 的 body/header padding：

```tsx
<Modal title="设置" open={open} onCancel={onClose} footer={null}>
  <div className={styles.content}>{children}</div>
</Modal>
```

```css
.content {
  padding-block-start: var(--app-padding-sm);
}
```

## 确需改 antd 自身属性时

按这个顺序，仍不要用 Modules 去硬盖：

1. 组件 `styles` / `classNames` 只调 antd **未独占** 或文档允许的外观（如滚动 `max-height`、`overflow`）。
2. 全局一致的组件度量用主题 `components.Modal` 等 token（如 `headerMarginBottom`）。
3. 最后才用 CSS Modules 里收窄的 `:global(.ant-xxx)`，且只覆盖必要属性。

```tsx
// ❌ classNames 上的 padding 常被 antd bodyPadding:0 清掉
<Modal classNames={{ body: styles.body }} />
```

```css
/* ❌ */
.body {
  padding-block-start: var(--app-padding-sm);
}
```

```tsx
// ✅ 空隙写在自有内容层
<Modal>
  <div className={styles.content}>{children}</div>
</Modal>
```
