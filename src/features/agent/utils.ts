import type { QuestionAnswerDto, QuestionDto } from '@/lib/api';
import type { ProviderEntry, ProviderModel, ReasoningTier } from '@/types/provider';
import { DEFAULT_MODEL_ID, DEFAULT_PROVIDER_ID } from './constants';
import type {
  ChatCascaderOption,
  ChatModelOption,
  ChatPart,
  ChatPartKind,
  ChatReasoningOption,
  QuestionDraft,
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

/** 本轮结束时给最后一段补上结束时间，便于展示思考用时 */
export function closeAssistantParts(parts: ChatPart[], now: number): ChatPart[] {
  const last = parts[parts.length - 1];
  if (!last || last.endedAt != null) return parts;
  return parts.map((part, index) =>
    index === parts.length - 1 ? { ...part, endedAt: now } : part,
  );
}
