---
description: Modal 遮罩关闭用 mask.closable；内容高出视口时在 body 内滚动，滚动条与内容留出间隔
alwaysApply: false
paths:
  - 'src/**/*.tsx'
  - 'src/**/*.module.css'
---

# 遮罩关闭

Modal、Drawer 点击遮罩是否关闭，写在 `mask` 上。提交或生成过程中要拦住关闭时，把 `closable` 设为 false。

```tsx
<Modal mask={{ closable: !submitting }} onCancel={onClose} />
```

`modal.confirm` 同样写 `mask: { closable: false }`。旧的 `maskClosable` 已弃用，见 `antd-deprecations.md`。

# 框内滚动

内容可能高出视口、又要把标题和底部按钮留在视口里时，滚动放在 Modal 的 body 上。`max-height` 统一用全局变量 `var(--modal-body-max-height)`（定义在 `src/styles/global.css`），`overflow-y: auto`。不要再手写 `calc(100vh - …)`。`min-height` 可按场景自定。滚动条和内容的 16px 间隔写在 body 里面的一层上。

```tsx
<Modal classNames={{ body: styles.body }}>
  <div className={styles.inset}>{children}</div>
</Modal>
```

```css
.body {
  max-height: var(--modal-body-max-height);
  overflow-y: auto;
}

.inset {
  padding-inline-end: 16px;
}
```

短内容不要加这层滚动。

**不要**在 `classNames.body` 对应的 CSS Modules 里写 `padding`：antd 6 的 `bodyPadding: 0` 由 CSS-in-JS 注入，会压过 Modules（标题与正文的额外间距应写在自有内容层，见 `antd-style-override.md`）。

```tsx
// ❌ 滚动条间隔写在 body 上，既可能被清掉，也容易左右不对称
<Modal classNames={{ body: styles.body }} styles={{ body: { paddingInlineEnd: 16 } }} />
```
