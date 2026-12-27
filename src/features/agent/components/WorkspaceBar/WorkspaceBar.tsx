import { FolderAddOutlined } from '@ant-design/icons';
import { Button, Flex, Popconfirm, Select, Tag, Typography } from 'antd';
import styles from './WorkspaceBar.module.css';
import type { WorkspaceBarProps } from './types';

/** 聊天页工作区选择、添加、重新指定路径和移除 */
export default function WorkspaceBar({
  workspaces,
  selectedId,
  disabled,
  onSelect,
  onAdd,
  onRelocate,
  onRemove,
  onRefresh,
}: WorkspaceBarProps) {
  const selected = workspaces.find((item) => item.id === selectedId);
  const isDefault = selected?.kind === 'default';

  return (
    <Flex align="center" gap="var(--app-margin-xs)" wrap className={styles.bar}>
      <Typography.Text type="secondary">工作区</Typography.Text>
      <Select
        allowClear
        className={styles.select}
        aria-label="工作区"
        placeholder="请选择工作区"
        value={selectedId}
        disabled={disabled}
        onChange={(value) => onSelect(value ?? undefined)}
        onOpenChange={(open) => {
          if (open) onRefresh();
        }}
        options={workspaces.map((item) => ({
          value: item.id,
          label: item.available ? item.name : `${item.name}（不可用）`,
        }))}
      />
      <Button icon={<FolderAddOutlined />} disabled={disabled} onClick={onAdd}>
        添加工作区
      </Button>
      {selected && (
        <Typography.Text
          type="secondary"
          ellipsis={{ tooltip: selected.rootPath }}
          className={styles.path}
        >
          {selected.rootPath}
        </Typography.Text>
      )}
      {selected && !selected.available && <Tag color="warning">不可用</Tag>}
      {selected && !isDefault && (
        <Button size="small" disabled={disabled} onClick={() => onRelocate(selected.id)}>
          重新指定路径
        </Button>
      )}
      {selected && !isDefault && (
        <Popconfirm
          title="移除后会删除工作区登记与本机计划文件，不会删除项目文件夹。确定移除？"
          okText="移除"
          cancelText="取消"
          okButtonProps={{ danger: true }}
          onConfirm={() => onRemove(selected.id)}
        >
          <Button size="small" danger disabled={disabled}>
            移除
          </Button>
        </Popconfirm>
      )}
    </Flex>
  );
}
