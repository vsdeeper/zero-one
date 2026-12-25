---
description: antd DatePicker：输入或点选日期、日期范围。只选时刻用 TimePicker；要看整月面板用 Calendar。
paths:
  - 'src/**/*.tsx'
---

# DatePicker

## 本项目约定

支持 `placeholder` 的日期选择必须写占位，禁止留空。没有更具体文案时用「请选择」。范围选择分别写起止占位。

```tsx
<DatePicker placeholder="请选择" />
<DatePicker.RangePicker placeholder={['请选择', '请选择']} />
```
