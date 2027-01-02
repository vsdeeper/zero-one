import type { AgentUsageDto, PlanDto, QuestionDto, RunMode } from '@/lib/api';
import type { ReasoningTier } from '@/types/provider';
import type { ChatMessage, QuestionDraft } from '../types';

/** 单个工作区会话在前端留下的界面与运行状态，切走后继续收事件 */
export type SessionRuntime = {
  loaded: boolean;
  messages: ChatMessage[];
  historyCursor?: number;
  hasMoreHistory: boolean;
  usage?: AgentUsageDto;
  currentTurn: number;
  finishedTurn: number;
  sending: number;
  cancelRequested: boolean;
  runningMode?: RunMode;
  pendingQuestion?: { callId: string; questions: QuestionDto[] };
  questionDrafts: QuestionDraft[];
  mode: RunMode;
  selectedModel?: string | null;
  selectedReasoning?: ReasoningTier;
  plans: PlanDto[];
  title?: string;
  executingPlanId?: string;
  executingTurn?: number;
  errorNotified: boolean;
  /** 已应用到界面的最大事件序号；更小或相等的事件不再重放 */
  lastSeq: number;
};

/** 新会话或尚未打开过的会话的初始界面状态 */
export function emptySessionRuntime(): SessionRuntime {
  return {
    loaded: false,
    messages: [],
    hasMoreHistory: false,
    currentTurn: 0,
    finishedTurn: 0,
    sending: 0,
    cancelRequested: false,
    questionDrafts: [],
    mode: 'execute',
    plans: [],
    errorNotified: false,
    lastSeq: 0,
  };
}
