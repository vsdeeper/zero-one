---
description: antd Listy：按行展示一组数据。短列表保持非虚拟，长列表再开 virtual。需要排序、筛选、分页时用 Table。
paths:
  - 'src/**/*.tsx'
---

# Listy

## 本项目约定

antd 6.6 起 `List` 已废弃、下一大版本移除，列表统一用 `Listy`，并从 `antd` 导入；不要直接引用底层 `@rc-component/listy`。

- 数据源用 `items`（不是 `dataSource`），行渲染用 `itemRender`（不是 `renderItem`）。
- `rowKey` 必填；字符串数组等没有 id 的场景，用函数返回唯一值。
- `Listy` 没有 `Item` 子组件，行内需要左右分布时用 antd `Flex`（如 `justify="space-between"`），不手写 CSS flex 容器。
- 短列表保持默认非虚拟（`virtual` 默认 `false`），不用传 `height`；长列表才开 `virtual`。

```tsx
<Listy
  items={snapshots}
  rowKey={(name) => name}
  itemRender={(name) => (
    <div className={styles.snapshotRow}>
      <span>{name}</span>
      <span className={styles.tags}>
        <Tag color="blue">{name}</Tag>
      </span>
    </div>
  )}
/>
```

`List` / `List.Item` 已废弃，见 `../antd-deprecations.md`。
