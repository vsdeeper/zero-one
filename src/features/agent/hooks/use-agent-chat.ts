import { useMemo, useRef, useState } from 'react';
import { App } from 'antd';
import { useProvidersSettings } from '@/components/model-providers';
import { cancelAgent, startAgent, toErrorMessage, type AgentEventDto } from '@/lib/api';
import type { ReasoningTier } from '@/types/provider';
import {
  appendAssistantPart,
  closeAssistantParts,
  createChatId,
  findProviderModel,
  listChatCascaderOptions,
  listChatModelOptions,
  listChatReasoningOptions,
  pickDefaultModelValue,
  pickDefaultReasoningTier,
  resolveChatReasoning,
  resolveProviderBaseUrl,
  toChatCascaderValue,
} from '../utils';
import type { ChatMessage, ChatPartKind } from '../types';

/** 会话运行时：挂在 App 层，切菜单不丢消息、不取消循环 */
export function useAgentChat() {
  const { message } = App.useApp();
  const { settings } = useProvidersSettings();
  const sessionIdRef = useRef(createChatId());
  // 同步挡住 loading 生效前的重复提交；running 只驱动界面
  const runningRef = useRef(false);
  const errorNotifiedRef = useRef(false);
  // Channel 可能晚于 agent_start 落定；sessionId 整段会话复用，用轮次丢掉上一轮迟到事件
  const turnRef = useRef(0);
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [draft, setDraft] = useState('');
  const [running, setRunning] = useState(false);
  // undefined：尚未手选，跟默认模型；null：用户点了清空
  const [selectedModel, setSelectedModel] = useState<string | null>();
  // undefined：尚未手选档位，跟默认 high
  const [selectedReasoning, setSelectedReasoning] = useState<ReasoningTier>();

  const modelOptions = useMemo(() => listChatModelOptions(settings.items), [settings.items]);
  // 手选模型若已不在当前列表，回落默认项，避免级联框画出内部 value
  const modelValue =
    selectedModel === null
      ? undefined
      : selectedModel && modelOptions.some((item) => item.value === selectedModel)
        ? selectedModel
        : pickDefaultModelValue(modelOptions);
  const selectedOption = modelOptions.find((item) => item.value === modelValue);
  const currentModel = selectedOption
    ? findProviderModel(settings.items, selectedOption.providerId, selectedOption.modelId)
    : undefined;
  const reasoningOptions = useMemo(() => listChatReasoningOptions(currentModel), [currentModel]);
  const reasoningValue =
    selectedReasoning && reasoningOptions.some((item) => item.value === selectedReasoning)
      ? selectedReasoning
      : pickDefaultReasoningTier(reasoningOptions);
  const cascaderOptions = useMemo(() => listChatCascaderOptions(settings.items), [settings.items]);
  const cascaderValue = toChatCascaderValue(modelValue, reasoningValue);

  const appendAssistantDelta = (kind: ChatPartKind, text: string) => {
    const now = Date.now();
    setMessages((current) => {
      const next = [...current];
      const last = next[next.length - 1];
      if (!last || last.role !== 'assistant') return current;
      next[next.length - 1] = {
        ...last,
        parts: appendAssistantPart(last.parts, kind, text, now),
      };
      return next;
    });
  };

  const finishAssistant = () => {
    const now = Date.now();
    setMessages((current) => {
      const next = [...current];
      const last = next[next.length - 1];
      if (!last || last.role !== 'assistant') return current;
      next[next.length - 1] = {
        ...last,
        parts: closeAssistantParts(last.parts, now),
        streaming: false,
        endedAt: Math.max(now, last.startedAt),
      };
      return next;
    });
    runningRef.current = false;
    setRunning(false);
  };

  const handleEvent = (event: AgentEventDto, turn: number) => {
    if (turn !== turnRef.current || !runningRef.current) return;
    if (event.sessionId !== sessionIdRef.current) return;
    if (event.kind === 'textDelta') {
      appendAssistantDelta('text', event.text);
      return;
    }
    if (event.kind === 'reasoningDelta') {
      appendAssistantDelta('reasoning', event.text);
      return;
    }
    if (event.kind === 'turnFinished') {
      finishAssistant();
      return;
    }
    if (event.kind === 'error') {
      errorNotifiedRef.current = true;
      message.error(event.message);
    }
  };

  const send = async (raw: string) => {
    const input = raw.trim();
    if (!input || runningRef.current) return;
    const option = modelOptions.find((item) => item.value === modelValue);
    if (!option) {
      message.warning('请先选择模型，或在设置中添加供应商');
      return;
    }

    const model = findProviderModel(settings.items, option.providerId, option.modelId);
    const reasoning = resolveChatReasoning(model, reasoningValue);

    runningRef.current = true;
    errorNotifiedRef.current = false;
    const turn = ++turnRef.current;
    setMessages((current) => [
      ...current,
      {
        id: createChatId(),
        role: 'user',
        content: input,
        streaming: false,
      },
      {
        id: createChatId(),
        role: 'assistant',
        parts: [],
        streaming: true,
        startedAt: Date.now(),
        endedAt: null,
      },
    ]);
    // Sender 提交后不会自动清空，收下这条输入后再清草稿
    setDraft('');
    setRunning(true);

    try {
      await startAgent(
        {
          sessionId: sessionIdRef.current,
          turnId: turn,
          input,
          providerId: option.providerId,
          model: option.modelId,
          baseUrl: resolveProviderBaseUrl(option.providerId),
          reasoningEnabled: reasoning.reasoningEnabled,
          reasoningEffort: reasoning.reasoningEffort,
          maxOutputTokens: model?.maxOutputTokens ?? null,
        },
        (event) => handleEvent(event, turn),
      );
    } catch (error) {
      if (turn !== turnRef.current) return;
      if (!errorNotifiedRef.current) {
        message.error(toErrorMessage(error));
      }
      if (runningRef.current) {
        finishAssistant();
      }
    }
  };

  const cancel = async () => {
    if (!runningRef.current) return;
    try {
      await cancelAgent(sessionIdRef.current, turnRef.current);
    } catch (error) {
      message.error(toErrorMessage(error));
    }
  };

  return {
    messages,
    draft,
    setDraft,
    running,
    modelOptions,
    modelValue,
    setSelectedModel: (value: string | null | undefined) => {
      setSelectedModel(value);
      setSelectedReasoning(undefined);
    },
    reasoningOptions,
    reasoningValue,
    setSelectedReasoning,
    cascaderOptions,
    cascaderValue,
    setCascaderValue: (path: string[] | undefined) => {
      if (!path?.length) {
        setSelectedModel(null);
        setSelectedReasoning(undefined);
        return;
      }
      setSelectedModel(path[0] ?? null);
      setSelectedReasoning(path[1] as ReasoningTier | undefined);
    },
    send,
    cancel,
  };
}

export type AgentChatController = ReturnType<typeof useAgentChat>;
