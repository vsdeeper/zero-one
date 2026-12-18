---
description: Select 加上 allowClear，已选项可以清空
alwaysApply: false
paths:
  - 'src/**/*.tsx'
---

# 选择框可清除

`Select` 加上 `allowClear`。有选中值时出现清空图标，点掉后回到 `placeholder`。必填字段靠校验提示空值，清空按钮仍然保留。

```tsx
<Select allowClear placeholder="请选择" options={options} />
```

不要让用户只能换成别的选项、清不掉当前值：

```tsx
<Select options={options} />
```

禁用、只展示当前值的选择框不用加。
