import type { AgentItemDto, QuestionAnswerDto, QuestionDto } from '@/lib/api';
import type { ProviderEntry, ProviderModel, ReasoningTier } from '@/types/provider';
import { DEFAULT_MODEL_ID, DEFAULT_PROVIDER_ID } from './constants';
import type {
  AssistantChatMessage,
  ChatCascaderOption,
  ChatMessage,
  ChatModelOption,
  ChatPart,
  ChatPartKind,
  ChatReasoningOption,
  QuestionDraft,
  SteerChatMessage,
  UserChatMessage,
} from './types';

/** 把已配置供应商模型摊成下拉选项 */
export function listChatModelOptions(entries: ProviderEntry[]): ChatModelOption[] {
  return entries.flatMap((entry) =>
    entry.models.map((model) => ({
      value: `${entry.id}::${model.id}`,
      label: `${model.displayName || model.id}`,
      providerId: entry.id,
      modelId: model.id,
    })),
  );
}

/** 默认优先 deepseek-flash，没有则回落第一项 */
export function pickDefaultModelValue(options: ChatModelOption[]): string | undefined {
  const preferred = options.find(
    (item) => item.providerId === DEFAULT_PROVIDER_ID && item.modelId === DEFAULT_MODEL_ID,
  );
  return preferred?.value ?? options[0]?.value;
}

export function findProviderModel(
  entries: ProviderEntry[],
  providerId: string,
  modelId: string,
): ProviderModel | undefined {
  return entries
    .find((entry) => entry.id === providerId)
    ?.models.find((model) => model.id === modelId);
}

/** 当前模型可选档位；功能级关闭推理时不提供选项 */
export function listChatReasoningOptions(model: ProviderModel | undefined): ChatReasoningOption[] {
  if (!model?.reasoningEnabled) return [];
  return model.reasoningLevels.map((item) => ({
    value: item.tier,
    label: item.tier,
  }));
}

/** 把供应商模型收成级联：第一级模型，第二级该模型的推理档位 */
export function listChatCascaderOptions(entries: ProviderEntry[]): ChatCascaderOption[] {
  return entries.flatMap((entry) =>
    entry.models.map((model) => {
      const option: ChatCascaderOption = {
        value: `${entry.id}::${model.id}`,
        label: `${model.displayName || model.id}`,
        title: '',
      };
      const children = listChatReasoningOptions(model);
      if (children.length === 0) return option;
      return {
        ...option,
        children: children.map((item) => ({
          value: item.value,
          label: item.label,
          title: '',
        })),
      };
    }),
  );
}

/** 级联当前值：有档位时带上第二级，否则只含模型 */
export function toChatCascaderValue(
  modelValue: string | undefined,
  reasoningValue: ReasoningTier | undefined,
): string[] | undefined {
  if (!modelValue) return undefined;
  return reasoningValue ? [modelValue, reasoningValue] : [modelValue];
}

/** 默认 high；模型未配置 high 时回落第一档非 off */
export function pickDefaultReasoningTier(
  options: ChatReasoningOption[],
): ReasoningTier | undefined {
  return (
    options.find((item) => item.value === 'high')?.value ??
    options.find((item) => item.value !== 'off')?.value ??
    options[0]?.value
  );
}

/** 聊天请求用的推理参数：功能关闭或档位 off 时不传强度；档位被删光时仍开启思考但不传强度 */
export function resolveChatReasoning(
  model: ProviderModel | undefined,
  tier?: ReasoningTier | null,
): {
  reasoningEnabled: boolean;
  reasoningEffort: string | null;
} {
  if (!model?.reasoningEnabled) {
    return { reasoningEnabled: false, reasoningEffort: null };
  }
  const selected =
    (tier ? model.reasoningLevels.find((item) => item.tier === tier) : undefined) ??
    model.reasoningLevels.find((item) => item.tier === 'high') ??
    model.reasoningLevels.find((item) => item.tier !== 'off');
  if (selected?.tier === 'off') {
    return { reasoningEnabled: false, reasoningEffort: null };
  }
  if (!selected) {
    return { reasoningEnabled: true, reasoningEffort: null };
  }
  return {
    reasoningEnabled: true,
    reasoningEffort: selected.apiValue,
  };
}

export function createChatId(): string {
  if (typeof crypto !== 'undefined' && 'randomUUID' in crypto) {
    return crypto.randomUUID();
  }
  return `chat-${Date.now()}-${Math.random().toString(16).slice(2)}`;
}

/** 把一段流式增量接到助手 parts 末尾；类型变了就新开一段，不跨段拼接 */
export function appendAssistantPart(
  parts: ChatPart[],
  kind: ChatPartKind,
  text: string,
  now: number,
): ChatPart[] {
  if (!text) return parts;
  const last = parts[parts.length - 1];
  if (last?.kind === kind) {
    return parts.map((part, index) =>
      index === parts.length - 1 ? { ...part, text: part.text + text } : part,
    );
  }
  const closed =
    last && last.endedAt == null
      ? parts.map((part, index) => (index === parts.length - 1 ? { ...part, endedAt: now } : part))
      : parts;
  return [...closed, { id: createChatId(), kind, text, startedAt: now, endedAt: null }];
}

/** 去掉模型写在选项前的 A. / A: 一类序号，序号由界面统一添加 */
export function stripOptionPrefix(label: string): string {
  const trimmed = label.trim();
  const matched = trimmed.match(/^[A-Za-z]\s*[.．:：、)）]\s*(.+)$/);
  const rest = matched?.[1]?.trim();
  return rest ? rest : trimmed;
}

/** 选项前依次标 A、B、C…… */
export function optionLetter(index: number): string {
  return String.fromCharCode(65 + index);
}

/** 提问卡打开时为每题准备空草稿 */
export function emptyQuestionDrafts(questions: QuestionDto[]): QuestionDraft[] {
  return questions.map(() => ({
    selected: [],
    otherSelected: false,
    otherText: '',
    skipped: false,
  }));
}

/** 把本地草稿整理成提交给后端的作答；跳过时不带选项和「其他」 */
export function draftToAnswer(draft: QuestionDraft, questionIndex: number): QuestionAnswerDto {
  if (draft.skipped) {
    return { questionIndex, selected: [], other: null, skipped: true };
  }
  const other = draft.otherSelected ? draft.otherText.trim() : '';
  return {
    questionIndex,
    selected: draft.selected,
    other: other ? other : null,
    skipped: false,
  };
}

/** 实时输出只保留末尾一段，避免长命令把界面撑满 */
export function capOutput(text: string, limit = 20000): string {
  return text.length <= limit ? text : text.slice(text.length - limit);
}

/** 工具结果是否表示本轮被中断或取消，而不是正常跑完 */
export function isInterruptedToolOutput(output: string | undefined): boolean {
  if (!output) return false;
  return output.startsWith('本轮已中断') || output === '已取消';
}

/** 助手消息里是否已有中断或取消的工具结果 */
export function hasInterruptedTools(parts: ChatPart[]): boolean {
  return parts.some((part) => part.kind === 'tool' && isInterruptedToolOutput(part.output));
}

/** 把工具结果写回对应调用；插话会把同一轮拆成多段助手消息，结果可能落在后一段 */
function applyToolResult(
  messages: ChatMessage[],
  assistant: AssistantChatMessage | undefined,
  callId: string,
  output: string | undefined,
  isError: boolean | null,
) {
  const apply = (message: ChatMessage | undefined) => {
    if (message?.role !== 'assistant') return false;
    const part = message.parts.find((entry) => entry.kind === 'tool' && entry.callId === callId);
    if (!part) return false;
    part.output = output;
    part.toolStatus = isError ? 'error' : 'success';
    return true;
  };
  if (apply(assistant)) return;
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    if (apply(messages[index])) return;
  }
}

/** 进行中的一轮没有落库时间，从恢复时刻重新计时，避免标题停在已完成且用时为 0 */
function resumeActiveAssistant(message: AssistantChatMessage, now: number): AssistantChatMessage {
  const last = message.parts.length - 1;
  return {
    ...message,
    streaming: true,
    startedAt: now,
    endedAt: null,
    parts: message.parts.map((part, index) => {
      const runningTool = part.kind === 'tool' && (part.toolStatus ?? 'loading') === 'loading';
      // 已结束的工具保持原来的结束时间，避免恢复后耗时重新累计
      const openTail = index === last && part.kind !== 'tool';
      if (!runningTool && !openTail) return part;
      return { ...part, startedAt: now, endedAt: null };
    }),
  };
}

/** 条目落库时间；旧数据或测试缺省时记 0 */
function itemCreatedAt(item: AgentItemDto): number {
  return item.createdAt > 0 ? item.createdAt : 0;
}

/** 段开始时间；没有单独起止时回落到写入时间 */
function itemStartedAt(item: AgentItemDto): number {
  return item.startedAt && item.startedAt > 0 ? item.startedAt : itemCreatedAt(item);
}

/** 段结束时间；没有单独起止时回落到开始时间 */
function itemEndedAt(item: AgentItemDto): number {
  return item.endedAt && item.endedAt > 0 ? item.endedAt : itemStartedAt(item);
}

/** 工具执行开始时间；没有落库执行起点时记 0，避免把写入时间当成执行耗时 */
function toolStartedAt(item: AgentItemDto): number {
  return item.startedAt && item.startedAt > 0 ? item.startedAt : 0;
}

/** 工具执行结束时间；没有落库终点时保持空 */
function toolEndedAt(item: AgentItemDto): number | null {
  return item.endedAt && item.endedAt > 0 ? item.endedAt : null;
}

/** 把历史条目上的提问、审批和执行起止补到工具片段上 */
function applyHistoryToolMeta(part: ChatPart, item: AgentItemDto) {
  const startedAt = toolStartedAt(item);
  const endedAt = toolEndedAt(item);
  if (startedAt > 0) part.startedAt = startedAt;
  if (endedAt != null) part.endedAt = endedAt;
  if (item.questions) part.questions = item.questions;
  if (item.approval) part.approval = item.approval;
  if (item.approvalStatus) part.approvalStatus = item.approvalStatus;
  if (item.questionAnswers) part.questionAnswers = item.questionAnswers;
  if (item.questionEndedByMessage) part.questionEndedByMessage = true;
}

/** 新一段开始时，把上一段的结束时间补到这一刻 */
function closePreviousPart(assistant: AssistantChatMessage, at: number) {
  const last = assistant.parts[assistant.parts.length - 1];
  if (!last || at <= 0) return;
  if (last.endedAt == null || last.endedAt === last.startedAt || last.endedAt === 0) {
    last.endedAt = at;
  }
}

/** 把落库条目还原成消息流；系统说明与隐藏工具结果不展示 */
export function itemsToMessages(
  items: AgentItemDto[],
  activeTurn?: number | null,
  now = Date.now(),
): ChatMessage[] {
  const messages: ChatMessage[] = [];
  let assistant: AssistantChatMessage | undefined;
  let assistantTurn: number | undefined;
  let turnStartedAt = 0;
  let assistantLastAt = 0;
  const hiddenCalls = new Set(
    items
      .filter((item) => item.kind === 'toolResult' && item.hidden && item.callId)
      .map((item) => item.callId as string),
  );
  const closeAssistant = () => {
    if (!assistant) return;
    assistant.streaming = false;
    const endedAt = assistantLastAt || assistant.startedAt;
    assistant.endedAt = endedAt;
    closePreviousPart(assistant, endedAt);
    const last = assistant.parts[assistant.parts.length - 1];
    if (last && (last.endedAt == null || last.endedAt === 0)) {
      last.endedAt = endedAt;
    }
    // 重启后未配对调用会补上中断结果，标题不能再写成已完成
    if (hasInterruptedTools(assistant.parts)) assistant.interrupted = true;
    messages.push(assistant);
    assistant = undefined;
    assistantTurn = undefined;
    assistantLastAt = 0;
  };
  for (const item of items) {
    if (item.kind === 'system') continue;
    if (item.kind === 'user') {
      closeAssistant();
      if (item.steerId) {
        const steer: SteerChatMessage = {
          id: `item-${item.seq}`,
          role: 'system',
          steerId: item.steerId,
          content: item.text ?? '',
          status: 'injected',
          waitingApproval: item.waitingApproval,
          endsQuestion: item.endsQuestion,
          streaming: false,
        };
        messages.push(steer);
        continue;
      }
      turnStartedAt = itemCreatedAt(item);
      const user: UserChatMessage = {
        id: `item-${item.seq}`,
        role: 'user',
        content: item.text ?? '',
        streaming: false,
      };
      messages.push(user);
      continue;
    }
    if (item.kind === 'toolCall' && item.callId && hiddenCalls.has(item.callId)) continue;
    if (item.kind === 'toolResult' && item.hidden) continue;
    const at = itemCreatedAt(item);
    const startedAt = itemStartedAt(item);
    const endedAt = itemEndedAt(item);
    if (!assistant) {
      const turnStart = turnStartedAt || startedAt;
      assistant = {
        id: `turn-${item.turnId}-${item.seq}`,
        role: 'assistant',
        parts: [],
        streaming: false,
        startedAt: turnStart,
        endedAt: turnStart,
      };
      assistantTurn = item.turnId;
    }
    if (item.kind === 'reasoning' && item.text) {
      closePreviousPart(assistant, startedAt);
      assistant.parts.push({
        id: `item-${item.seq}`,
        kind: 'reasoning',
        text: item.text,
        startedAt,
        endedAt,
      });
      assistantLastAt = endedAt || at || assistantLastAt;
    } else if (item.kind === 'assistantText' && item.text) {
      closePreviousPart(assistant, startedAt);
      assistant.parts.push({
        id: `item-${item.seq}`,
        kind: 'text',
        text: item.text,
        startedAt,
        endedAt,
      });
      assistantLastAt = endedAt || at || assistantLastAt;
    } else if (item.kind === 'toolCall') {
      closePreviousPart(assistant, at || startedAt);
      const toolPart: ChatPart = {
        id: `item-${item.seq}`,
        kind: 'tool',
        text: '',
        startedAt: toolStartedAt(item),
        endedAt: toolEndedAt(item),
        callId: item.callId ?? undefined,
        name: item.name ?? undefined,
        arguments: item.arguments ?? undefined,
        toolStatus: item.turnId === activeTurn ? 'loading' : 'error',
        output: item.turnId === activeTurn ? undefined : '本轮已中断',
      };
      applyHistoryToolMeta(toolPart, item);
      assistant.parts.push(toolPart);
      assistantLastAt = toolEndedAt(item) || at || assistantLastAt;
    } else if (item.kind === 'toolResult' && item.callId) {
      applyToolResult(messages, assistant, item.callId, item.output ?? undefined, item.isError);
      const owner = assistant.parts.some(
        (part) => part.kind === 'tool' && part.callId === item.callId,
      )
        ? assistant
        : [...messages]
            .reverse()
            .find(
              (message) =>
                message.role === 'assistant' &&
                message.parts.some((part) => part.kind === 'tool' && part.callId === item.callId),
            );
      if (owner?.role === 'assistant') {
        const part = owner.parts.find(
          (entry) => entry.kind === 'tool' && entry.callId === item.callId,
        );
        if (part) applyHistoryToolMeta(part, item);
      }
      assistantLastAt = at || assistantLastAt;
    }
    if (item.limitReached) {
      if (assistant) {
        assistant.limitReached = true;
      } else {
        for (let index = messages.length - 1; index >= 0; index -= 1) {
          const message = messages[index];
          if (message?.role === 'assistant') {
            message.limitReached = true;
            break;
          }
        }
      }
    }
  }
  const resumeTurn = assistantTurn;
  closeAssistant();
  const last = messages[messages.length - 1];
  // 只有当前页最后一条仍是进行中的助手消息时才恢复输出中，避免加载更早历史时把旧回复标成工作中
  if (activeTurn != null && resumeTurn === activeTurn && last?.role === 'assistant') {
    messages[messages.length - 1] = resumeActiveAssistant(last, now);
  }
  return messages;
}

/** 本轮结束时给最后一段补上结束时间，便于展示思考用时 */
export function closeAssistantParts(parts: ChatPart[], now: number): ChatPart[] {
  const last = parts[parts.length - 1];
  if (!last || last.endedAt != null) return parts;
  return parts.map((part, index) =>
    index === parts.length - 1 ? { ...part, endedAt: now } : part,
  );
}
