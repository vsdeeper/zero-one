---
description: antd Switch：两种状态间切换且立刻生效。只做状态标记、还要再提交的用 Checkbox。
paths:
  - 'src/**/*.tsx'
  - 'src/**/*.module.css'
---

# Switch

## 本项目约定

`Switch`（以及同类「标签 + 紧凑控件」）在竖排 `Form` 里默认也是上下结构；统一改成左右：标签与问号在左，控件在右，两端拉开。单字段用 `layout="horizontal"`，再用 CSS Module 把控件收成固宽并 `space-between`。

```tsx
<Form.Item
  className={styles.switchField}
  layout="horizontal"
  labelAlign="start"
  label="推理等级"
  name="reasoningEnabled"
  valuePropName="checked"
  tooltip="开关为功能级；档位 off 为任务级无思考"
  colon={false}
>
  <Switch />
</Form.Item>
```

```css
.switchField :global(.ant-form-item-row) {
  flex-wrap: nowrap;
  align-items: center;
  justify-content: space-between;
}

.switchField :global(.ant-form-item-control) {
  flex: none;
  width: auto;
  max-width: none;
}
```

不要保持竖排标签在上、开关在下：

```tsx
<Form.Item label="推理等级" name="reasoningEnabled" valuePropName="checked">
  <Switch />
</Form.Item>
```

也不要用外层 `Flex` 手写标签再放 `Switch`，仍走 `Form.Item`。`labelAlign` 用 `start` / `end`，不要用已弃用的 `left` / `right`。
