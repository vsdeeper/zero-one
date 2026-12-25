---
description: antd Table：大量结构化数据的展现，或需要排序、搜索、分页、自定义操作。简单行列表用 Listy。
paths:
  - 'src/**/*.tsx'
---

# Table

## 本项目约定

列表表格用 `rowKey="id"` 和 `size="middle"`。列定义放在旁边的 `columns.tsx`。

```tsx
<Table
  rowKey="id"
  size="middle"
  columns={columns}
  dataSource={items}
  pagination={{
    current,
    pageSize,
    total,
    showSizeChanger: true,
  }}
/>
```

一次把数据全部取出时，`pagination={false}`。

操作列用 `Button type="link" size="small"`，不要套 `Space`。删除用 `danger`，确认仍用 `Popconfirm`。需要等待时用按钮自带的 `loading`。link 按钮默认有左右内边距，第一个按钮去掉左侧内边距，和表头「操作」左对齐。

```tsx
{
  title: '操作',
  key: 'actions',
  width: 180,
  render: (_, record) => (
    <div className={styles.actions}>
      <Button
        type="link"
        size="small"
        loading={previewingId === record.id}
        onClick={() => onPreview(record)}
      >
        试听
      </Button>
      <Button type="link" size="small" onClick={() => onSelect(record)}>
        选择
      </Button>
      <Popconfirm
        title="确定删除这条记录？"
        okText="删除"
        cancelText="取消"
        okButtonProps={{ danger: true }}
        onConfirm={() => onDelete(record)}
      >
        <Button type="link" size="small" danger>
          删除
        </Button>
      </Popconfirm>
    </div>
  ),
}
```

```css
/* link 按钮默认有左右内边距，去掉第一个的左侧，和表头「操作」对齐。 */
.actions :global(.ant-btn:first-child) {
  padding-inline-start: 0;
}
```

不要把行操作写成 `Typography.Link`，也不要再套 `Space` 拉开间距：

```tsx
<Space size="middle">
  <Typography.Link onClick={() => onEdit(record)}>编辑</Typography.Link>
</Space>
```
