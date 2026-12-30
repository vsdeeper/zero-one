import type { ChatPart } from '../../../../../../../../../../types';
import type { ApproveHandler } from '../../../../types';

export type ApprovalActionsProps = {
  part: ChatPart;
  onApprove: ApproveHandler;
};
