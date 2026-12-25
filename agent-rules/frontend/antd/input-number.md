---
description: antd InputNumber：输入标准数字，并限制步进和最小最大值。自由文本用 Input。
paths:
  - 'src/**/*.tsx'
---

# InputNumber

## 本项目约定

必须写 `placeholder`。没有更具体文案时用「请输入」。

表单里的 `InputNumber` 撑满所在列。antd 默认宽度是 90px，运行时写在组件 class 上，行内宽度才能压过它。

超过大约 16 位（超出 `Number.MAX_SAFE_INTEGER`）时，控件会把值收成另一个 `number`，保存下来的已不是用户输入。除非需求明确给了最大值，否则默认加 `max={Number.MAX_SAFE_INTEGER}`。已有更小业务上限时用该上限，不必再叠安全整数。

```tsx
<InputNumber style={{ width: '100%' }} min={0} max={Number.MAX_SAFE_INTEGER} placeholder="请输入" />
```

业务上限示例：

```tsx
<InputNumber style={{ width: '100%' }} min={0} max={100} placeholder="请输入" />
```

不要只在 CSS Module 里写 `width: 100%`，注入样式会盖掉它。一行里并排多个数字框时，撑满各自分到的那一列，不要缩回 90px。不要省略上限：

```tsx
<InputNumber style={{ width: '100%' }} min={1} placeholder="请输入" />
```
