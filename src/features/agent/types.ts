import type { ReasoningTier } from '@/types/provider';
import type { AgentChatController } from './hooks/use-agent-chat';

export type AgentPageProps = {
  chat: AgentChatController;
};

/** 聊天页一条气泡：用户、助手或插话系统提示 */
export type ChatRole = 'user' | 'assistant' | 'system';

export type ChatPartKind = 'text' | 'reasoning' | 'tool';

export type ToolCallStatus = 'loading' | 'success' | 'error';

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
  toolStatus?: ToolCallStatus;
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
