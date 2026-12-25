---
description: antd Input：单行、密码、搜索和多行文本输入。数值用 InputNumber。
paths:
  - 'src/**/*.tsx'
---

# Input

## 本项目约定

凡支持 `placeholder` 的文本控件都必须写占位，禁止留空。没有更具体文案时用「请输入」。搜索框、带格式示例或需要点明范围的字段写自己的提示。

```tsx
<Input placeholder="请输入" />
<Input.Password placeholder="请输入" />
```

`Input.TextArea` 默认让用户拖右下角改变高度，用 `rows` 给定初始行数。antd 自带 `resize: vertical`。

```tsx
<Input.TextArea rows={2} placeholder="请输入" />
```

不要用 `autoSize`。它会写入 `resize: none` 和 `max-height`，拖动手柄失效：

```tsx
<Input.TextArea autoSize={{ minRows: 2, maxRows: 6 }} />
```

外层已经撑满高度时，仍保留 `resize: vertical`。
