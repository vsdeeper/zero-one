---
description: antd Popconfirm：挂在目标附近的轻量二次确认。确认不挂在某一个按钮上时，才考虑 modal.confirm。
paths:
  - 'src/**/*.tsx'
---

# Popconfirm

## 本项目约定

挂在按钮或链接上的二次确认默认用 `Popconfirm` 包住触发按钮，不要先 `modal.confirm`。

```tsx
<Popconfirm
  title="重新运行会覆盖当前产出。确定继续？"
  okText="重新运行"
  cancelText="取消"
  onConfirm={onRerun}
>
  <Button type="primary">重新运行</Button>
</Popconfirm>
```

删除同样默认用 `Popconfirm`。确认按钮文案是「删除」，并标成危险操作。

```tsx
<Popconfirm
  title="确定删除这条记录？"
  okText="删除"
  cancelText="取消"
  okButtonProps={{ danger: true }}
  onConfirm={onDelete}
>
  <Button type="link" size="small" danger>
    删除
  </Button>
</Popconfirm>
```

按钮在表单里时不要用 `htmlType="submit"`，放到 `onConfirm` 里再提交，避免气泡出现前就提交。
