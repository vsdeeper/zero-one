---
description: antd Cascader：省市区、组织层级这类关联数据，在同一浮层里逐级选完。平铺选项用 Select。
paths:
  - 'src/**/*.tsx'
---

# Cascader

## 本项目约定

支持 `placeholder` 的级联选择必须写占位，禁止留空。没有更具体文案时用「请选择」。

```tsx
<Cascader placeholder="请选择" options={options} />
```
