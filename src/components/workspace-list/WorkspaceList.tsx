import { PlusOutlined } from '@ant-design/icons';
import { Conversations } from '@ant-design/x';
import { Flex, Popconfirm, Typography } from 'antd';
import type { WorkspaceListProps } from './types';
import styles from './WorkspaceList.module.css';

/** 侧栏工作区列表：点选进入该工作区对话 */
export default function WorkspaceList({
  workspaces,
  selectedId,
  onSelect,
  onAdd,
  onRelocate,
  onRemove,
}: WorkspaceListProps) {
  return (
    <div className={styles.list}>
      <Flex align="center" justify="space-between" className={styles.header}>
        <Typography.Text type="secondary">工作区</Typography.Text>
      </Flex>
      <Conversations
        activeKey={selectedId}
        onActiveChange={(key) => onSelect(String(key))}
        creation={{
          label: '添加工作区',
          icon: <PlusOutlined />,
          onClick: onAdd,
        }}
        items={workspaces.map((item) => ({
          key: item.id,
          label: item.available ? item.name : `${item.name}（不可用）`,
          disabled: false,
        }))}
        menu={(item) => {
          const workspace = workspaces.find((entry) => entry.id === item.key);
          if (!workspace || workspace.kind === 'default') return undefined;
          return {
            items: [
              { key: 'relocate', label: '重新指定路径' },
              {
                key: 'remove',
                label: (
                  <Popconfirm
                    title="移除后会删除工作区登记、对话与本机计划文件，不会删除项目文件夹。确定移除？"
                    okText="移除"
                    cancelText="取消"
                    okButtonProps={{ danger: true }}
                    onConfirm={() => onRemove(workspace.id)}
                  >
                    移除
                  </Popconfirm>
                ),
                danger: true,
              },
            ],
            onClick: ({ key }) => {
              if (key === 'relocate') onRelocate(workspace.id);
            },
          };
        }}
      />
    </div>
  );
}
