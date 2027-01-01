import { Bubble, type BubbleListProps } from '@ant-design/x';
import { memo, useRef } from 'react';
import { BUBBLE_ROLES, STEER_LABEL } from '../../constants';
import AssistantContent from './components/AssistantContent';
import { BUBBLE_LIST_STYLES } from './constants';
import { useHistoryAnchor } from './hooks/use-history-anchor';
import { useStickToBottom } from './hooks/use-stick-to-bottom';
import type { MessageAreaProps } from './types';
import styles from './MessageArea.module.css';

/** 消息区：用户消息、助手消息和插话；空会话不放引导内容 */
function MessageArea({ messages, onApprove, hasMore, onLoadMore, resetKey }: MessageAreaProps) {
  const loadingMore = useRef(false);
  const { boxRef, contentRef, holdPosition, releaseHold, syncPinned } = useStickToBottom(
    resetKey,
    messages,
  );
  const { beginAnchor, finishAnchor } = useHistoryAnchor(
    messages,
    boxRef,
    holdPosition,
    releaseHold,
    syncPinned,
  );

  return (
    <div
      ref={boxRef}
      className={styles.messageArea}
      onScroll={(event) => {
        syncPinned();
        if (!hasMore || !onLoadMore || loadingMore.current) return;
        if (event.currentTarget.scrollTop > 48) return;
        loadingMore.current = true;
        beginAnchor();
        void onLoadMore().finally(() => {
          loadingMore.current = false;
          finishAnchor();
        });
      }}
    >
      {messages.length > 0 ? (
        <div ref={contentRef}>
          <Bubble.List
            autoScroll={false}
            role={BUBBLE_ROLES}
            styles={BUBBLE_LIST_STYLES}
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
                        interrupted={item.interrupted}
                        onApprove={onApprove}
                      />
                    ),
                  },
                ];
              }
              if (item.role === 'system') {
                const noDivider = Boolean(item.waitingApproval || item.endsQuestion);
                const hint =
                  item.waitingApproval && item.status === 'queued'
                    ? '等待审批，审批处理后交给智能助手'
                    : item.endsQuestion && item.status === 'discarded'
                      ? '未交给智能助手'
                      : undefined;
                const items: NonNullable<BubbleListProps['items']> = [];
                if (!noDivider) {
                  items.push({
                    key: `${item.id}-label`,
                    role: 'divider',
                    content: STEER_LABEL,
                    dividerProps: { plain: true },
                  });
                }
                items.push({ key: item.id, role: 'user', content: item.content });
                if (hint) {
                  items.push({ key: `${item.id}-hint`, role: 'system', content: hint });
                }
                return items;
              }
              return [{ key: item.id, role: item.role, content: item.content }];
            })}
          />
        </div>
      ) : null}
    </div>
  );
}

export default memo(MessageArea);
