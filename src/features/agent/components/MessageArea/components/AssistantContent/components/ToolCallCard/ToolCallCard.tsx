import { ThoughtChain } from '@ant-design/x';
import { Flex } from 'antd';
import { memo, useState } from 'react';
import ToolDetail from './components/ToolDetail';
import ToolDuration from './components/ToolDuration';
import ToolText from './components/ToolText';
import { useAutoCollapseHold } from '../../hooks/use-auto-collapse-hold';
import styles from './ToolCallCard.module.css';
import type { ToolCallCardProps } from './types';
import {
  displayName,
  formatShellDescription,
  formatToolContent,
  hasToolDetail,
  isQuestionWaiting,
  isToolTiming,
} from './utils';

/** 工具调用卡片：耗时跟在工具名后弱化显示，审批与结果放在展开内容里；等待审批时保持展开 */
function ToolCallCard({ part, onApprove, onManualExpand }: ToolCallCardProps) {
  const status = part.toolStatus ?? 'loading';
  const running = status === 'loading';
  const failed = status === 'error';
  const content = formatToolContent({
    name: part.name,
    arguments: part.arguments,
    output: part.output,
    failed,
    running,
    workspaceRoot: part.workspaceRoot,
    approval: part.approval,
  });
  const isShell = part.name === 'run_shell';
  const isQuestion = part.name === 'ask_question';
  const key = part.callId ?? part.id;
  const [userExpanded, setUserExpanded] = useState(false);
  const [collapsedAfterDecision, setCollapsedAfterDecision] = useState(false);
  const pending = part.approvalStatus === 'pending';
  const questionWaiting = isQuestionWaiting(part);
  const forceOpen = pending || (isShell && part.approvalStatus === 'allowed' && running);
  // 允许后执行失败时保留展开便于查看输出；成功、拒绝或取消后由 holdAfterFinish 再停留一会儿再收起
  const failedAfterAllow = part.approvalStatus === 'allowed' && failed;
  const autoCollapse =
    (Boolean(part.approval) && !pending && !running && !failedAfterAllow) ||
    (isQuestion && !running);
  const holdAfterFinish = useAutoCollapseHold(autoCollapse);
  const stayOpen =
    (Boolean(part.approval) || (isQuestion && !questionWaiting)) &&
    !collapsedAfterDecision &&
    (!autoCollapse || holdAfterFinish);
  const expanded = forceOpen || stayOpen || userExpanded;
  const expandedKeys = expanded ? [key] : [];

  const name = displayName(part.name);
  let description;
  if (isShell) {
    description = <ToolText segments={formatShellDescription(part)} />;
  } else if (!isQuestion && content.summary.length > 0) {
    description = <ToolText segments={content.summary} workspaceRoot={part.workspaceRoot} />;
  }

  return (
    <ThoughtChain
      className={styles.chain}
      style={{ width: '100%' }}
      expandedKeys={expandedKeys}
      onExpand={(keys) => {
        if (forceOpen) return;
        const open = keys.includes(key);
        if (part.approval || isQuestion) setCollapsedAfterDecision(!open);
        setUserExpanded(open);
        if (open) onManualExpand?.();
      }}
      styles={{
        item: { width: '100%' },
        itemContent: { width: '100%', marginBottom: 0 },
      }}
      items={[
        {
          key,
          title: (
            <Flex component="span" align="center" gap="var(--app-margin-xs)">
              <span>{name}</span>
              {isToolTiming(part) && <ToolDuration key={part.startedAt} part={part} />}
            </Flex>
          ),
          description,
          icon: false,
          blink: running,
          collapsible: true,
          content: hasToolDetail(part, content) ? (
            <ToolDetail part={part} content={content} onApprove={onApprove} />
          ) : undefined,
        },
      ]}
    />
  );
}

// 工具片段引用不变时跳过，避免同一条回复追加文字或刷新用时时重新整理工具结果
export default memo(ToolCallCard);
