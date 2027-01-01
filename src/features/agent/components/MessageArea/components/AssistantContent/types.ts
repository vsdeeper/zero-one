import type { ApprovalDecision } from '@/lib/api';
import type { ChatPart } from '../../../../types';

/** 耗时数值与单位；展示格式由 DurationText 统一拼接 */
export type DurationValue = {
  duration: number;
  unit: '毫秒' | '秒' | '分钟' | '小时';
};

export type AssistantContentProps = {
  parts: ChatPart[];
  streaming: boolean;
  startedAt: number;
  endedAt: number | null;
  limitReached?: boolean;
  interrupted?: boolean;
  onApprove: (callId: string, decision: ApprovalDecision) => Promise<void>;
};
