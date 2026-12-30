import type { ReactNode } from 'react';
import type { ChatPart } from '../../../../../../../../../../types';
import type { ApproveHandler } from '../../../../types';

export type ApprovalCardProps = {
  part: ChatPart;
  onApprove: ApproveHandler;
  /** 审批结束后放在路径下方的工具结果 */
  result?: ReactNode;
};
