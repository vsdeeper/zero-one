import type { ApprovalDecision } from '@/lib/api';
import type { ChatMessage } from '../../types';

export type MessageAreaProps = {
  messages: ChatMessage[];
  /** 空会话快捷提示的发送；引用需保持稳定，消息区才能在输入时跳过重新渲染 */
  onSend: (input: string) => Promise<boolean>;
  onApprove: (callId: string, decision: ApprovalDecision) => Promise<void>;
  hasMore?: boolean;
  onLoadMore?: () => Promise<void>;
};
