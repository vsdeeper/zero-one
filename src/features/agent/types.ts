import type { ReasoningTier } from '@/types/provider';

/** 聊天页一条气泡：用户或助手 */
export type ChatRole = 'user' | 'assistant';

export type ChatPartKind = 'text' | 'reasoning';

/** 助手流式输出的一段；同类型连续增量留在本段，类型切换则新开一段 */
export type ChatPart = {
  id: string;
  kind: ChatPartKind;
  text: string;
  startedAt: number;
  endedAt: number | null;
};

export type UserChatMessage = {
  id: string;
  role: 'user';
  content: string;
  streaming: false;
};

export type AssistantChatMessage = {
  id: string;
  role: 'assistant';
  parts: ChatPart[];
  streaming: boolean;
  startedAt: number;
  endedAt: number | null;
};

export type ChatMessage = UserChatMessage | AssistantChatMessage;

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
