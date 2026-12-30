import type { ChatPart } from '../../../../../../../../types';
import type { ApproveHandler, ToolContent } from '../../types';

export type ToolDetailProps = {
  part: ChatPart;
  content: ToolContent;
  onApprove: ApproveHandler;
};
