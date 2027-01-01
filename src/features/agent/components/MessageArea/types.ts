import type { ApprovalDecision } from '@/lib/api';
import type { ChatMessage } from '../../types';

export type MessageAreaProps = {
  messages: ChatMessage[];
  onApprove: (callId: string, decision: ApprovalDecision) => Promise<void>;
  hasMore?: boolean;
  onLoadMore?: () => Promise<void>;
  /** 切换工作区或会话时重新贴底 */
  resetKey?: string;
};
