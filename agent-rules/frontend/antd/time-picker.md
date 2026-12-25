---
description: antd TimePicker：输入或点选时刻。选日期用 DatePicker。
paths:
  - 'src/**/*.tsx'
---

# TimePicker

## 本项目约定

支持 `placeholder` 的时间选择必须写占位，禁止留空。没有更具体文案时用「请选择」。范围选择分别写起止占位。

```tsx
<TimePicker placeholder="请选择" />
<TimePicker.RangePicker placeholder={['请选择', '请选择']} />
```
