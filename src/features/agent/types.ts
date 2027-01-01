import type { ApprovalDto, QuestionAnswerDto, QuestionDto, ToolResultMetaDto } from '@/lib/api';
import type { ReasoningTier } from '@/types/provider';
import type { WorkspaceDto } from '@/lib/api';
import type { AgentChatController } from './hooks/use-agent-chat';

export type AgentPageProps = {
  chat: AgentChatController;
  workspace?: WorkspaceDto;
  unavailable: boolean;
};

/** 聊天页一条气泡：用户、助手或插话系统提示 */
export type ChatRole = 'user' | 'assistant' | 'system';

export type ChatPartKind = 'text' | 'reasoning' | 'tool';

export type ToolCallStatus = 'loading' | 'success' | 'error';

export type ApprovalStatus = 'pending' | 'allowed' | 'denied' | 'cancelled';

/** 提问卡一道题的本地草稿；其他选项单独标记，便于区分未填写 */
export type QuestionDraft = {
  selected: number[];
  otherSelected: boolean;
  otherText: string;
  skipped: boolean;
};

/** 助手流式输出的一段；同类型连续增量留在本段，类型切换则新开一段 */
export type ChatPart = {
  id: string;
  kind: ChatPartKind;
  text: string;
  startedAt: number;
  endedAt: number | null;
  callId?: string;
  name?: string;
  arguments?: string;
  /** 这次工具调用执行时使用的工作区根路径 */
  workspaceRoot?: string;
  output?: string;
  /** shell 执行中的实时输出，结束时以 output 为准 */
  liveOutput?: string;
  toolStatus?: ToolCallStatus;
  approval?: ApprovalDto;
  approvalStatus?: ApprovalStatus;
  questions?: QuestionDto[];
  questionAnswers?: QuestionAnswerDto[];
  questionEndedByMessage?: boolean;
  meta?: ToolResultMetaDto;
};

export type UserChatMessage = {
  id: string;
  role: 'user';
  content: string;
  streaming: false;
};

/** 插话状态：排队中、已注入、取消后丢弃；作为新一轮普通消息时转为 user */
export type SteerStatus = 'queued' | 'injected' | 'discarded';

export type SteerChatMessage = {
  id: string;
  role: 'system';
  steerId: string;
  content: string;
  status: SteerStatus;
  /** 等待审批期间发出的插话：不显示分隔线，改为系统提示 */
  waitingApproval?: boolean;
  /** 结束提问等待的插话：不显示分隔线 */
  endsQuestion?: boolean;
  streaming: false;
};

export type AssistantChatMessage = {
  id: string;
  role: 'assistant';
  parts: ChatPart[];
  streaming: boolean;
  startedAt: number;
  endedAt: number | null;
  limitReached?: boolean;
  /** 退出、取消或还原时本轮没有正常结束 */
  interrupted?: boolean;
};

export type ChatMessage = UserChatMessage | AssistantChatMessage | SteerChatMessage;

/** 模型下拉的一项：供应商 + 模型 */
export type ChatModelOption = {
  value: string;
  label: string;
  providerId: string;
  modelId: string;
};

/** 推理档位下拉的一项，取值来自当前模型配置 */
export type ChatReasoningOption = {
  value: ReasoningTier;
  label: string;
};

/** 模型 / 推理档位级联选项：无推理的模型是叶子，有推理的模型挂档位子节点 */
export type ChatCascaderOption = {
  value: string;
  label: string;
  /** 空串：去掉菜单项原生 title，避免悬浮提示 */
  title: string;
  children?: ChatCascaderOption[];
};
