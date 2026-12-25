---
description: antd Select：下拉选择或更完整的多选。选项少于约 5 个且需要全部可见时优先 Radio；可输可选的输入用 AutoComplete。
paths:
  - 'src/**/*.tsx'
---

# Select

## 本项目约定

`Select` 加上 `allowClear`。有选中值时出现清空图标，点掉后回到 `placeholder`。必填字段靠校验提示空值，清空按钮仍然保留。

支持 `placeholder` 的选择控件必须写占位。没有更具体文案时用「请选择」。搜索或需要点明范围时写自己的提示。

```tsx
<Select allowClear placeholder="请选择" options={options} />
```

不要让用户只能换成别的选项、清不掉当前值，也不要漏写占位：

```tsx
<Select options={options} />
```

禁用、只展示当前值的选择框不用加 `allowClear`。
