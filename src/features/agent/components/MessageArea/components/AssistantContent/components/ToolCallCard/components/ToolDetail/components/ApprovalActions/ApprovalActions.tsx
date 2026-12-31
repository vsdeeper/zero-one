import { Button, Flex, Typography } from 'antd';
import { useState } from 'react';
import type { ApprovalDecision } from '@/lib/api';
import styles from './ApprovalActions.module.css';
import type { ApprovalActionsProps } from './types';

/** 审批卡片标题右侧的操作区：等待时提供按钮，结束后显示结果状态 */
export default function ApprovalActions({ part, onApprove }: ApprovalActionsProps) {
  const [submitting, setSubmitting] = useState(false);
  const status = part.approvalStatus ?? 'pending';
  const callId = part.callId ?? part.id;

  const decide = async (decision: ApprovalDecision) => {
    if (submitting) return;
    setSubmitting(true);
    try {
      await onApprove(callId, decision);
    } finally {
      setSubmitting(false);
    }
  };

  if (status === 'pending') {
    return (
      <Flex align="center" gap="var(--app-margin-xs)">
        <Button
          aria-label="拒绝"
          variant="text"
          size="small"
          shape="round"
          disabled={submitting}
          onClick={() => {
            void decide('deny');
          }}
        >
          拒绝
        </Button>
        <Button
          aria-label="允许"
          size="small"
          shape="round"
          type="primary"
          loading={submitting}
          onClick={() => {
            void decide('allow');
          }}
        >
          允许
        </Button>
      </Flex>
    );
  }

  if (status === 'allowed') {
    return (
      <Typography.Text type="success" className={styles.status}>
        已允许
      </Typography.Text>
    );
  }
  if (status === 'denied') {
    return (
      <Typography.Text type="danger" className={styles.status}>
        已拒绝
      </Typography.Text>
    );
  }
  return (
    <Typography.Text type="secondary" className={styles.status}>
      已取消
    </Typography.Text>
  );
}
