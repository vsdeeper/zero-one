import type { ChatPart } from '../../../../../../../../../../types';
import type { ApproveHandler } from '../../../../types';

export type ShellCardProps = {
  part: ChatPart;
  onApprove: ApproveHandler;
};
