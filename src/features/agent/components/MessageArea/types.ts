import type { ApprovalDecision } from '@/lib/api';
import type { ChatMessage } from '../../types';

export type MessageAreaProps = {
  messages: ChatMessage[];
  onApprove: (callId: string, decision: ApprovalDecision) => Promise<void>;
  hasMore?: boolean;
  onLoadMore?: () => Promise<void>;
};
