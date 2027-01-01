import { useRef } from 'react';
import { DashboardOutlined, MessageOutlined, PlusOutlined } from '@ant-design/icons';
import { Conversations } from '@ant-design/x';
import { Button, Flex, Tooltip } from 'antd';
import { OVERVIEW_ITEM_KEY, WORKSPACE_GROUP, WORKSPACE_GROUP_ANCHOR_KEY } from './constants';
import { useStripNativeTitles } from './hooks/use-strip-native-titles';
import type { WorkspaceListProps } from './types';
import styles from './WorkspaceList.module.css';

/** 侧栏导航：工作台、聊天与工作区分组，同一套 Conversations 布局 */
export default function WorkspaceList({
  workspaces,
  selectedId,
  overviewActive,
  onSelectOverview,
  onSelect,
  onAdd,
  onRelocate,
  onArchive,
  onRemove,
}: WorkspaceListProps) {
  const activeKey = overviewActive ? OVERVIEW_ITEM_KEY : selectedId;
  const chat = workspaces.find((item) => item.kind === 'chat');
  const userWorkspaces = workspaces.filter((item) => item.kind === 'user');
  // 分组至少要有一项才会渲染标题；无自建工作区时用隐藏项把标题和添加按钮留住
  const showGroupAnchor = Boolean(chat) && userWorkspaces.length === 0;
  const listRef = useRef<HTMLDivElement>(null);
  useStripNativeTitles(listRef);

  return (
    <div ref={listRef} className={styles.list}>
      <Conversations
        activeKey={activeKey}
        onActiveChange={(key) => {
          if (key === OVERVIEW_ITEM_KEY) {
            onSelectOverview();
            return;
          }
          onSelect(String(key));
        }}
        groupable={{
          label: () => (
            <Flex align="center" justify="space-between" className={styles.groupTitle}>
              <span>{WORKSPACE_GROUP}</span>
              <Tooltip title="添加工作区">
                {/* 文本按钮默认正文色，比分组标题更重 */}
                <Button
                  type="text"
                  size="small"
                  shape="circle"
                  className={styles.add}
                  styles={{ root: { color: 'inherit' } }}
                  icon={<PlusOutlined />}
                  aria-label="添加工作区"
                  onClick={(event) => {
                    event.stopPropagation();
                    onAdd();
                  }}
                />
              </Tooltip>
            </Flex>
          ),
        }}
        items={[
          {
            key: OVERVIEW_ITEM_KEY,
            label: '工作台',
            icon: <DashboardOutlined />,
          },
          ...(chat
            ? [
                {
                  key: chat.id,
                  label: chat.available ? chat.name : `${chat.name}（不可用）`,
                  icon: <MessageOutlined />,
                },
              ]
            : []),
          ...userWorkspaces.map((item) => ({
            key: item.id,
            label: item.available ? item.name : `${item.name}（不可用）`,
            group: WORKSPACE_GROUP,
          })),
          ...(showGroupAnchor
            ? [
                {
                  key: WORKSPACE_GROUP_ANCHOR_KEY,
                  label: '',
                  group: WORKSPACE_GROUP,
                  disabled: true,
                  className: styles.groupAnchor,
                },
              ]
            : []),
        ]}
        menu={(item) => {
          const workspace = workspaces.find((entry) => entry.id === item.key);
          if (!workspace || workspace.kind === 'chat') return undefined;
          return {
            items: [
              { key: 'relocate', label: '重新指定路径' },
              { key: 'archive', label: '归档' },
              { key: 'remove', label: '删除', danger: true },
            ],
            onClick: ({ key, domEvent }) => {
              domEvent.stopPropagation();
              if (key === 'relocate') onRelocate(workspace.id);
              if (key === 'archive') onArchive(workspace.id);
              if (key === 'remove') onRemove(workspace.id);
            },
          };
        }}
      />
    </div>
  );
}
