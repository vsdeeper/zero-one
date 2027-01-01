import { Think } from '@ant-design/x';
import { XMarkdown } from '@ant-design/x-markdown';
import { Flex, Typography } from 'antd';
import { memo } from 'react';
import { formatThinkDuration, hasAnswerBody, isProcessPart } from './utils';
import { useNow } from './hooks/use-now';
import DurationText from './components/DurationText';
import FileRender from './components/FileRender';
import ToolCallCard from './components/ToolCallCard';
import TurnFold from './components/TurnFold';
import type { AssistantContentProps } from './types';
import styles from './AssistantContent.module.css';

const MARKDOWN_COMPONENTS = { code: FileRender };

/** 助手气泡：外层折叠收起思考、工具调用，以及工具调用之前或之间的正文；最后的答复始终按流式顺序展示 */
function AssistantContent({
  parts,
  streaming,
  startedAt,
  endedAt,
  limitReached,
  interrupted,
  onApprove,
}: AssistantContentProps) {
  // 有可收起的过程内容时，外层标题才提供折叠
  const collapsible = parts.some((_, index) => isProcessPart(parts, index));
  const answerStarted = hasAnswerBody(parts);
  const forceExpanded = parts.some(
    (part) => part.kind === 'tool' && part.approvalStatus === 'pending',
  );
  const now = useNow(
    streaming && parts.some((part) => part.kind === 'reasoning' && part.endedAt == null),
  );

  return (
    <TurnFold
      startedAt={startedAt}
      endedAt={endedAt}
      streaming={streaming}
      interrupted={interrupted}
      collapsible={collapsible}
      answerStarted={answerStarted}
      forceExpanded={forceExpanded}
    >
      {(expanded, markManualExpand) => (
        <Flex vertical gap="var(--app-margin-sm)" style={{ width: '100%' }}>
          {streaming && parts.length === 0 && (
            <div>
              <span className="ant-bubble-dot" role="status" aria-label="正在等待回复">
                <i className="ant-bubble-dot-item" />
                <i className="ant-bubble-dot-item" />
                <i className="ant-bubble-dot-item" />
              </span>
            </div>
          )}
          {parts.map((part, index) => {
            const last = index === parts.length - 1;
            const process = isProcessPart(parts, index);
            if (!expanded && process) return null;
            if (part.kind === 'tool') {
              return (
                <ToolCallCard
                  key={part.id}
                  part={part}
                  onApprove={onApprove}
                  onManualExpand={markManualExpand}
                />
              );
            }
            if (part.kind === 'reasoning') {
              const loading = streaming && last;
              return (
                <Think
                  key={part.id}
                  className={styles.think}
                  styles={{
                    content: { marginTop: 0, paddingInlineStart: 0, borderInlineStart: 0 },
                  }}
                  title={
                    <Flex component="span" align="center" gap="var(--app-margin-xxs)">
                      <span>思考了</span> <DurationText {...formatThinkDuration(part, now)} />
                    </Flex>
                  }
                  loading={loading}
                  blink={loading}
                  defaultExpanded={false}
                  onExpand={(open) => {
                    if (open) markManualExpand();
                  }}
                >
                  {part.text}
                </Think>
              );
            }
            return (
              <XMarkdown
                key={part.id}
                content={part.text}
                streaming={streaming && last}
                components={MARKDOWN_COMPONENTS}
              />
            );
          })}
          {limitReached && <Typography.Text type="warning">已达上限</Typography.Text>}
        </Flex>
      )}
    </TurnFold>
  );
}

// 历史消息的 parts 引用不变时跳过渲染，避免流式增量带动已结束的内容重新整理
export default memo(AssistantContent);
