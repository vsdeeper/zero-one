---
description: antd Modal：当前页正中处理事务、不希望跳转打断流程。挂在按钮上的确认用 Popconfirm；侧滑附加面板用 Drawer。
paths:
  - 'src/**/*.tsx'
  - 'src/**/*.module.css'
---

# Modal

## 本项目约定

点击遮罩是否关闭，写在 `mask` 上。提交或生成过程中要拦住关闭时，把 `closable` 设为 false。

```tsx
<Modal mask={{ closable: !submitting }} onCancel={onClose} />
```

确认框同样写 `mask: { closable: false }`。旧的 `maskClosable` 已弃用，见 `../antd-deprecations.md`。组件和 Hook 里需要确认框时走 `App.useApp()` 的 `modal`，禁止 `Modal.confirm` 静态调用。写法见 `app.md`。`modal.confirm` 只留给确认不挂在某一个按钮上的情况。

内容可能高出视口、又要把标题和底部按钮留在视口里时，滚动放在 Modal 的 body 上。`max-height` 统一用全局变量 `var(--modal-body-max-height)`，`overflow-y: auto`。不要再手写 `calc(100vh - …)`。`min-height` 可按场景自定。滚动条和内容的间隔写在 body 里面的一层上，间距用 `--app-padding`。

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
  padding-inline-end: var(--app-padding);
}
```

短内容不要加这层滚动。

**不要**在 `classNames.body` 对应的 CSS Modules 里写 `padding`：antd 6 的 `bodyPadding: 0` 由 CSS-in-JS 注入，会压过 Modules（标题与正文的额外间距应写在自有内容层，见 `../antd-style-override.md`）。

```tsx
// ❌ 滚动条间隔写在 body 上，既可能被清掉，也容易左右不对称
<Modal classNames={{ body: styles.body }} styles={{ body: { paddingInlineEnd: 16 } }} />
```

footer（以及 `extra`）里的操作按钮默认纯文字，不加 `icon`，如「取消」「保存」「编辑」「删除」。主操作用 `type="primary"`，危险操作用 `danger`。

```tsx
<Flex justify="flex-end" gap="var(--app-margin-xs)">
  <Button onClick={onCancel}>取消</Button>
  <Button type="primary" onClick={onSave}>
    保存
  </Button>
</Flex>
```
