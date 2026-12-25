import { Bubble, Prompts, Welcome, type BubbleListProps } from '@ant-design/x';
import { Flex } from 'antd';
import { memo } from 'react';
import { BUBBLE_ROLES, CHAT_PROMPTS, STEER_LABEL } from '../../constants';
import AssistantContent from './components/AssistantContent';
import type { MessageAreaProps } from './types';
import styles from './MessageArea.module.css';

/** 消息区：空会话的欢迎与快捷提示，以及用户消息、助手消息和插话 */
function MessageArea({ messages, onSend }: MessageAreaProps) {
  const empty = messages.length === 0;

  return (
    <div className={styles.messageArea}>
      {empty ? (
        <Flex vertical gap="var(--app-margin)" className={styles.empty}>
          <Welcome
            title="开始一段对话"
            description="可以询问当前工作区代码库的相关问题，助手会读取、列出和搜索工作区中的文件来回答。"
          />
          <Prompts
            title="你可以这样问"
            items={CHAT_PROMPTS.map((item) => ({
              key: item.key,
              label: item.label,
              description: item.description,
            }))}
            onItemClick={({ data }) => {
              void onSend(typeof data.label === 'string' ? data.label : '');
            }}
          />
        </Flex>
      ) : (
        <Bubble.List
          autoScroll
          role={BUBBLE_ROLES}
          items={messages.flatMap((item): NonNullable<BubbleListProps['items']> => {
            if (item.role === 'assistant') {
              return [
                {
                  key: item.id,
                  role: item.role,
                  content: (
                    <AssistantContent
                      parts={item.parts}
                      streaming={item.streaming}
                      startedAt={item.startedAt}
                      endedAt={item.endedAt}
                      limitReached={item.limitReached}
                    />
                  ),
                },
              ];
            }
            if (item.role === 'system') {
              // 分隔线始终标明「插话」；是否注入不改界面用词
              return [
                {
                  key: `${item.id}-label`,
                  role: 'divider',
                  content: STEER_LABEL,
                  dividerProps: { plain: true },
                },
                { key: item.id, role: 'user', content: item.content },
              ];
            }
            return [{ key: item.id, role: item.role, content: item.content }];
          })}
        />
      )}
    </div>
  );
}

export default memo(MessageArea);
