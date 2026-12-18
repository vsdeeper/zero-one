---
description: antd 已弃用 API 与控制台警告索引；写 antd 代码时避免旧写法，开发/测试中出现 antd Warning 须当场修掉并补进本表
alwaysApply: false
paths:
  - 'src/**/*.tsx'
---

# antd 弃用与警告

antd 的弃用 API 在 TypeScript 里仍是合法类型，Oxlint 也不会拦，只会在开发模式的控制台打印 `Warning: [antd: ...]`。写代码时按下表用新写法；出现新的 antd 警告，修掉代码并把对照补进本表，不要留着。

本表是索引：有对应组件规则的，详细写法与示例在该规则里，这里只列一行并指过去；暂无组件规则的，直接在本表写清楚。

| 组件 / 属性                 | 警告                                                                               | 改为                     | 详见            |
| --------------------------- | ---------------------------------------------------------------------------------- | ------------------------ | --------------- |
| `Form.Item` 的 `labelAlign` | `labelAlign=left\|right` is deprecated. Please use `labelAlign=start\|end` instead | `start` / `end`          | `antd-form.md`  |
| `Modal` 的 `maskClosable`   | `maskClosable` 已弃用，改用 `mask.closable`                                        | `mask={{ closable: … }}` | `antd-modal.md` |
| `List` / `List.Item`        | antd 6.6 起废弃，下一大版本移除                                                    | `Listy`（从 `antd`）     | `antd-list.md`  |

```tsx
<Form.Item layout="horizontal" labelAlign="start" label="推理等级">
  <Switch />
</Form.Item>
```

不要这样写：

```tsx
<Form.Item layout="horizontal" labelAlign="left" label="推理等级">
  <Switch />
</Form.Item>
```
