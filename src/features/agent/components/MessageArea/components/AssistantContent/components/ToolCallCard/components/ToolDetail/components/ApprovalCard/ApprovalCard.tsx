import { App, Card, Divider, Flex, Typography } from 'antd';
import { openPath, toErrorMessage } from '@/lib/api';
import FileRender from '../../../../../FileRender';
import ApprovalActions from '../ApprovalActions';
import ApprovalRisks from '../ApprovalRisks';
import styles from './ApprovalCard.module.css';
import type { ApprovalCardProps } from './types';
import { outsideApprovalPhrase } from './utils';

/** 区外读写的审批卡片：标题后始终写有效期，正文用「需要读取」等说明路径、改动和风险提示；结束后保留这句说明，结果用虚线隔开写在下方 */
export default function ApprovalCard({ part, onApprove, result }: ApprovalCardProps) {
  const { message } = App.useApp();
  const approval = part.approval;
  if (!approval || approval.kind === 'shell') return null;

  const status = part.approvalStatus ?? 'pending';
  const phrase = outsideApprovalPhrase(part.name, approval);
  const path = (
    <Typography.Link
      className={styles.path}
      onClick={() => {
        void openPath(approval.path, part.workspaceRoot ?? '').catch((error) => {
          message.error(toErrorMessage(error));
        });
      }}
    >
      {approval.path}
    </Typography.Link>
  );

  return (
    <Card
      size="small"
      style={{ width: '100%' }}
      title={
        <Flex component="span" align="center" gap="var(--app-margin-xs)">
          <span>审批</span>
          {approval.validity ? <span className={styles.validity}>{approval.validity}</span> : null}
        </Flex>
      }
      styles={{
        title: {
          fontWeight: 'normal',
          fontSize: 'var(--app-font-size-sm)',
          color: 'var(--app-color-text-tertiary)',
        },
      }}
      extra={<ApprovalActions part={part} onApprove={onApprove} />}
    >
      <Flex vertical gap="var(--app-margin-xs)">
        <span className={styles.lead}>
          {phrase.before}
          {path}
          {phrase.after}
        </span>
        {status === 'pending' && (
          <>
            {approval.kind === 'outsideWrite' && (
              <FileRender
                diff={{
                  name: approval.change.path,
                  oldContents: approval.change.oldText ?? '',
                  newContents: approval.change.newText,
                }}
                maxHeight
                autoHideScrollbar
              />
            )}
            <ApprovalRisks risks={approval.risks} />
          </>
        )}
        {status !== 'pending' && result ? (
          <>
            <Divider dashed style={{ margin: 0 }} />
            {result}
          </>
        ) : null}
      </Flex>
    </Card>
  );
}
