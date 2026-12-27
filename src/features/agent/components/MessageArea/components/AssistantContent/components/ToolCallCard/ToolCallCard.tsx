import { ThoughtChain } from '@ant-design/x';
import { Flex, Typography } from 'antd';
import { memo } from 'react';
import DurationText from '../DurationText';
import ToolResult from './components/ToolResult';
import ToolText from './components/ToolText';
import styles from './ToolCallCard.module.css';
import type { ToolCallCardProps } from './types';
import { displayName, formatDuration, formatToolContent, hasToolResultDetails } from './utils';

/** 工具调用卡片：耗时跟在工具名后弱化显示，使用情况放在标题下方的描述中，展开内容只放结果；执行中用标题闪动表示，不显示状态图标 */
function ToolCallCard({ part }: ToolCallCardProps) {
  const status = part.toolStatus ?? 'loading';
  const running = status === 'loading';
  const failed = status === 'error';
  const duration = formatDuration(part);
  const content = formatToolContent({
    name: part.name,
    arguments: part.arguments,
    output: part.output,
    failed,
    running,
    workspaceRoot: part.workspaceRoot,
  });
  const hasDetails = hasToolResultDetails(part.name, content);
  const name = displayName(part.name);
  return (
    <ThoughtChain
      className={styles.chain}
      style={{ width: '100%' }}
      styles={{
        item: { width: '100%' },
        itemContent: { width: '100%', marginBottom: 0 },
      }}
      items={[
        {
          key: part.callId ?? part.id,
          title: (
            <Flex component="span" align="center" gap="var(--app-margin-xs)">
              {failed ? (
                <Typography.Text type="danger">{name}</Typography.Text>
              ) : (
                <span>{name}</span>
              )}
              {duration && <DurationText {...duration} />}
            </Flex>
          ),
          description:
            content.summary.length > 0 ? (
              <ToolText segments={content.summary} workspaceRoot={part.workspaceRoot} />
            ) : undefined,
          icon: false,
          blink: running,
          collapsible: true,
          content: hasDetails ? (
            <ToolResult toolName={part.name} content={content} workspaceRoot={part.workspaceRoot} />
          ) : undefined,
        },
      ]}
    />
  );
}

// 工具片段引用不变时跳过，避免同一条回复追加文字或刷新用时时重新整理工具结果
export default memo(ToolCallCard);
