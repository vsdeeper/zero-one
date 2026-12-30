import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { App } from 'antd';
import { useProvidersSettings } from '@/components/model-providers';
import {
  answerAgent,
  approveAgent,
  cancelAgent,
  executeAgentPlan,
  getAgentPlan,
  startAgent,
  steerAgent,
  subscribeAgent,
  toErrorMessage,
  type AgentEventDto,
  type AgentModelParamsDto,
  type ApprovalDto,
  type ApprovalDecision,
  type PlanDto,
  type QuestionDto,
  type RunMode,
  type ToolResultMetaDto,
} from '@/lib/api';
import type { ReasoningTier } from '@/types/provider';
import {
  appendAssistantPart,
  capOutput,
  closeAssistantParts,
  createChatId,
  draftToAnswer,
  emptyQuestionDrafts,
  findProviderModel,
  listChatCascaderOptions,
  listChatModelOptions,
  listChatReasoningOptions,
  pickDefaultModelValue,
  pickDefaultReasoningTier,
  resolveChatReasoning,
  toChatCascaderValue,
} from '../utils';
import { MAIN_AGENT_ID } from '../constants';
import type {
  AssistantChatMessage,
  ChatMessage,
  ChatPart,
  ChatPartKind,
  QuestionDraft,
} from '../types';

function newAssistant(now: number): AssistantChatMessage {
  return {
    id: createChatId(),
    role: 'assistant',
    parts: [],
    streaming: true,
    startedAt: now,
    endedAt: null,
  };
}

/** 结束一则仍在输出的助手消息；未完成的工具记为中断 */
function closeStreamingAssistant(message: AssistantChatMessage, now: number): AssistantChatMessage {
  return {
    ...message,
    parts: closeAssistantParts(
      message.parts.map((part) =>
        part.kind === 'tool' && part.toolStatus === 'loading'
          ? {
              ...part,
              toolStatus: 'error',
              output: part.output ?? (part.approvalStatus === 'pending' ? '已取消' : '本轮已中断'),
              approvalStatus: part.approvalStatus === 'pending' ? 'cancelled' : part.approvalStatus,
              endedAt: now,
            }
          : part,
      ),
      now,
    ),
    streaming: false,
    endedAt: Math.max(now, message.startedAt),
  };
}

/**
 * 取当前应接收输出的助手消息，以及新助手消息的插入位置。
 * 尚未注入或已标明未生效的插话不改变输出位置，输出仍留在插话上方；
 * 插话注入后的输出放到插话下方。
 */
function assistantTarget(messages: ChatMessage[]): { index: number; insertAt: number } {
  let insertAt = messages.length;
  let index = messages.length - 1;
  while (index >= 0) {
    const message = messages[index];
    if (
      message?.role === 'system' &&
      (message.status === 'queued' || message.status === 'discarded')
    ) {
      insertAt = index;
      index -= 1;
      continue;
    }
    break;
  }
  for (; index >= 0; index -= 1) {
    const message = messages[index];
    if (message?.role === 'assistant') return { index, insertAt };
    if (message?.role === 'system' || message?.role === 'user') return { index: -1, insertAt };
  }
  return { index: -1, insertAt };
}

/** 会话运行时：挂在 App 层，切菜单不丢消息、不取消循环 */
export function useAgentChat() {
  const { message } = App.useApp();
  const { settings } = useProvidersSettings();
  const sessionIdRef = useRef(createChatId());
  // 同步挡住 loading 生效前的重复提交；running 只驱动界面
  const runningRef = useRef(false);
  const errorNotifiedRef = useRef(false);
  // 已知最新轮次与已结束的最新轮次都只增不减，命令返回和事件谁先到结果都一样
  const currentTurnRef = useRef(0);
  const finishedTurnRef = useRef(0);
  const sendingRef = useRef(0);
  // 命令返回前点了取消：先停已知轮次，新轮次登记后再停
  const cancelRequestedRef = useRef(false);
  // 发送与执行计划共用一个队列，等上一条命令受理后再发下一条
  const sendChainRef = useRef(Promise.resolve());
  const executingTurnRef = useRef<number | undefined>(undefined);
  const subscribedRef = useRef<Promise<void> | undefined>(undefined);
  const [messages, setMessagesState] = useState<ChatMessage[]>([]);
  const messagesRef = useRef<ChatMessage[]>([]);
  const setMessages = (update: ChatMessage[] | ((current: ChatMessage[]) => ChatMessage[])) => {
    setMessagesState((current) => {
      const next = typeof update === 'function' ? update(current) : update;
      messagesRef.current = next;
      return next;
    });
  };
  const [running, setRunning] = useState(false);
  const [pendingQuestion, setPendingQuestionState] = useState<{
    callId: string;
    questions: QuestionDto[];
  }>();
  const pendingQuestionRef = useRef<typeof pendingQuestion>(undefined);
  const setPendingQuestion = (value: typeof pendingQuestion) => {
    pendingQuestionRef.current = value;
    setPendingQuestionState(value);
  };
  const [questionDrafts, setQuestionDraftsState] = useState<QuestionDraft[]>([]);
  const questionDraftsRef = useRef<QuestionDraft[]>([]);
  const setQuestionDrafts = (value: QuestionDraft[]) => {
    questionDraftsRef.current = value;
    setQuestionDraftsState(value);
  };
  const [mode, setModeState] = useState<RunMode>('execute');
  const modeRef = useRef<RunMode>('execute');
  const setMode = useCallback((next: RunMode) => {
    modeRef.current = next;
    setModeState(next);
  }, []);
  const [runningMode, setRunningMode] = useState<RunMode>();
  const [plans, setPlans] = useState<PlanDto[]>([]);
  const [executingPlanId, setExecutingPlanId] = useState<string>();
  const [workspaceId, setWorkspaceId] = useState<string>();
  const workspaceRef = useRef<string | undefined>(undefined);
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
  // 输入区按引用比较属性，模型选择不变时保持同一个数组
  const cascaderValue = useMemo(
    () => toChatCascaderValue(modelValue, reasoningValue),
    [modelValue, reasoningValue],
  );

  // 工作区列表的加载依赖这个回调，保持引用稳定，避免重新加载后把选择重置为默认工作区
  const selectWorkspace = useCallback((id: string | undefined) => {
    workspaceRef.current = id;
    setWorkspaceId(id);
  }, []);

  const updateAssistant = (
    update: (message: AssistantChatMessage, now: number) => AssistantChatMessage,
    assistantId?: string,
  ) => {
    const now = Date.now();
    setMessages((current) => {
      if (assistantId) {
        return current.map((item) =>
          item.role === 'assistant' && item.id === assistantId ? update(item, now) : item,
        );
      }
      const { index, insertAt } = assistantTarget(current);
      if (index < 0) {
        const next = [...current];
        next.splice(insertAt, 0, update(newAssistant(now), now));
        return next;
      }
      const next = [...current];
      next[index] = update(next[index] as AssistantChatMessage, now);
      return next;
    });
  };

  const appendAssistantDelta = (kind: ChatPartKind, text: string, assistantId?: string) => {
    updateAssistant(
      (assistant, now) => ({
        ...assistant,
        streaming: true,
        parts: appendAssistantPart(assistant.parts, kind, text, now),
      }),
      assistantId,
    );
  };

  const startTool = (
    callId: string,
    name: string,
    args: string,
    workspaceRoot: string,
    assistantId?: string,
  ) => {
    updateAssistant((assistant, now) => {
      if (assistant.parts.some((part) => part.kind === 'tool' && part.callId === callId)) {
        return assistant;
      }
      const parts = closeAssistantParts(assistant.parts, now);
      const part: ChatPart = {
        id: createChatId(),
        kind: 'tool',
        text: '',
        startedAt: now,
        endedAt: null,
        callId,
        name,
        arguments: args,
        workspaceRoot,
        toolStatus: 'loading',
      };
      return { ...assistant, streaming: true, parts: [...parts, part] };
    }, assistantId);
  };

  const updateToolPart = (
    callId: string,
    update: (part: ChatPart, now: number) => ChatPart,
    assistantId?: string,
  ) => {
    const now = Date.now();
    setMessages((current) =>
      current.map((item) => {
        if (item.role !== 'assistant') return item;
        if (assistantId && item.id !== assistantId) return item;
        if (!item.parts.some((part) => part.kind === 'tool' && part.callId === callId)) {
          return item;
        }
        return {
          ...item,
          parts: item.parts.map((part) =>
            part.kind === 'tool' && part.callId === callId ? update(part, now) : part,
          ),
        };
      }),
    );
  };

  const finishTool = (
    callId: string,
    output: string,
    isError: boolean,
    meta?: ToolResultMetaDto | null,
  ) => {
    updateToolPart(callId, (part, now) => ({
      ...part,
      output,
      toolStatus: isError ? 'error' : 'success',
      endedAt: now,
      meta: meta ?? part.meta,
      // 成功结束说明后端已经继续执行；批准回写前到达的完成事件不能标成取消
      approvalStatus:
        part.approvalStatus === 'pending' && meta === null && isError
          ? 'cancelled'
          : part.approvalStatus,
      questionEndedByMessage:
        meta?.kind === 'question' ? meta.endedByMessage : part.questionEndedByMessage,
    }));
  };

  const applyApprovalRequired = (callId: string, approval: ApprovalDto) => {
    updateToolPart(callId, (part) => ({
      ...part,
      approval,
      approvalStatus: 'pending',
      toolStatus: 'loading',
    }));
  };

  const applyOutputDelta = (callId: string, delta: string) => {
    updateToolPart(callId, (part) => ({
      ...part,
      liveOutput: capOutput(`${part.liveOutput ?? ''}${delta}`),
    }));
  };

  const applyQuestionRequired = (callId: string, questions: QuestionDto[]) => {
    setPendingQuestion({ callId, questions });
    setQuestionDrafts(emptyQuestionDrafts(questions));
    updateToolPart(callId, (part) => ({ ...part, questions }));
  };

  const clearQuestion = () => {
    setPendingQuestion(undefined);
    setQuestionDrafts([]);
  };

  const finishAssistant = () => {
    const now = Date.now();
    setMessages((current) =>
      current.map((item) => {
        if (item.role !== 'assistant' || !item.streaming) return item;
        return closeStreamingAssistant(item, now);
      }),
    );
    clearQuestion();
    syncRunning();
  };

  const syncRunning = () => {
    const next = sendingRef.current > 0 || currentTurnRef.current > finishedTurnRef.current;
    runningRef.current = next;
    setRunning(next);
    if (!next) {
      setRunningMode(undefined);
      if (
        executingTurnRef.current !== undefined &&
        finishedTurnRef.current >= executingTurnRef.current
      ) {
        executingTurnRef.current = undefined;
        setExecutingPlanId(undefined);
      }
    }
  };

  const noteTurn = (turnId: number) => {
    if (turnId > currentTurnRef.current) currentTurnRef.current = turnId;
    syncRunning();
  };

  const noteFinished = (turnId: number) => {
    if (turnId > finishedTurnRef.current) finishedTurnRef.current = turnId;
    syncRunning();
  };

  const applySteerQueued = (event: Extract<AgentEventDto, { kind: 'steerQueued' }>) => {
    setMessages((current) =>
      current.map((item) =>
        item.role === 'system' && item.steerId === event.steerId
          ? {
              ...item,
              waitingApproval: event.waitingApproval,
              endsQuestion: event.endsQuestion,
            }
          : item,
      ),
    );
    if (event.endsQuestion) {
      const pending = pendingQuestionRef.current;
      if (pending) {
        updateToolPart(pending.callId, (part) => ({
          ...part,
          questionEndedByMessage: true,
        }));
      }
      clearQuestion();
    }
  };

  const applySteerDiscarded = (steerIds: string[]) => {
    setMessages((current) =>
      current.map((item) =>
        item.role === 'system' && steerIds.includes(item.steerId) && item.status !== 'injected'
          ? { ...item, status: 'discarded' }
          : item,
      ),
    );
  };

  /** 启动失败时先把仍排队的插话标成未生效，避免界面继续显示等待注入 */
  const discardQueuedSteers = () => {
    setMessages((current) =>
      current.map((item) =>
        item.role === 'system' && item.status === 'queued'
          ? { ...item, status: 'discarded' }
          : item,
      ),
    );
  };

  /** 标记插话已注入；`awaitReply` 表示本轮仍在运行，需要立即在插话下方显示等待中的回复 */
  const applySteerInjected = (steerIds: string[], awaitReply: boolean) => {
    const now = Date.now();
    setMessages((current) => {
      const next = current.map((item): ChatMessage =>
        item.role === 'system' &&
        steerIds.includes(item.steerId) &&
        (item.status === 'queued' || item.status === 'discarded')
          ? { ...item, status: 'injected' as const }
          : item,
      );
      const steerIndex = next.findIndex(
        (item) => item.role === 'system' && steerIds.includes(item.steerId),
      );
      // 插话气泡已转成用户消息或不存在：这是上一轮迟到事件，不能关掉新一轮仍在输出的助手
      if (steerIndex < 0) return next;
      const closed = next.flatMap((item, index): ChatMessage[] => {
        if (item.role !== 'assistant' || !item.streaming || index > steerIndex) return [item];
        // 上一条插话的等待气泡还没有内容，又注入了新的插话：移除，避免留下空回复
        if (awaitReply && item.parts.length === 0 && next[index - 1]?.role === 'system') return [];
        return [
          {
            ...item,
            parts: closeAssistantParts(item.parts, now),
            streaming: false,
            endedAt: Math.max(now, item.startedAt),
          },
        ];
      });
      if (!awaitReply) return closed;
      const lastSteerIndex = closed.findLastIndex(
        (item) => item.role === 'system' && steerIds.includes(item.steerId),
      );
      if (closed.slice(lastSteerIndex + 1).some((item) => item.role === 'assistant')) return closed;
      closed.splice(lastSteerIndex + 1, 0, newAssistant(now));
      return closed;
    });
  };

  const handleEventRef = useRef<(event: AgentEventDto) => void>(() => undefined);

  const handleEvent = (event: AgentEventDto) => {
    if (event.sessionId !== sessionIdRef.current) return;
    if (event.agentId !== MAIN_AGENT_ID) return;
    if (event.kind === 'planUpdated') {
      if (event.plan.status === 'completed' || event.plan.status === 'discarded') {
        setPlans((current) => current.filter((plan) => plan.id !== event.plan.id));
        return;
      }
      if (sendingRef.current === 0 && currentTurnRef.current <= finishedTurnRef.current) return;
      setPlans((current) => [
        ...current.filter((plan) => plan.workspaceId !== event.plan.workspaceId),
        event.plan,
      ]);
      return;
    }
    if (event.kind === 'steerDiscarded') {
      applySteerDiscarded(event.steerIds);
      return;
    }
    if (event.kind === 'steerInjected') {
      applySteerInjected(event.steerIds, currentTurnRef.current > finishedTurnRef.current);
      return;
    }
    if (event.kind === 'steerQueued') {
      applySteerQueued(event);
      return;
    }
    if (event.kind === 'turnStarted') {
      noteTurn(event.turnId);
      if (event.steerId) {
        const steerId = event.steerId;
        setMessages((current) => {
          if (current.some((item) => item.role === 'user' && item.id === steerId)) return current;
          return current.flatMap((item): ChatMessage[] =>
            item.role === 'system' && item.steerId === steerId
              ? [
                  { id: item.id, role: 'user', content: item.content, streaming: false },
                  newAssistant(Date.now()),
                ]
              : [item],
          );
        });
      }
      if (cancelRequestedRef.current) {
        cancelRequestedRef.current = false;
        void cancelAgent(event.sessionId, event.turnId);
      }
      return;
    }
    if ('turnId' in event) {
      // 事件可能早于命令返回；尚未记下轮次时先收下，已有更新轮次则丢掉旧轮事件
      if (currentTurnRef.current === 0) {
        if (sendingRef.current === 0) return;
        noteTurn(event.turnId);
      } else if (event.turnId !== currentTurnRef.current && event.kind !== 'turnFinished') return;
    }
    if (event.kind === 'textDelta') {
      appendAssistantDelta('text', event.text);
      return;
    }
    if (event.kind === 'reasoningDelta') {
      appendAssistantDelta('reasoning', event.text);
      return;
    }
    if (event.kind === 'toolStarted') {
      startTool(event.callId, event.name, event.arguments, event.workspaceRoot);
      return;
    }
    if (event.kind === 'toolFinished') {
      finishTool(event.callId, event.output, event.isError, event.meta);
      return;
    }
    if (event.kind === 'toolOutputDelta') {
      applyOutputDelta(event.callId, event.delta);
      return;
    }
    if (event.kind === 'approvalRequired') {
      applyApprovalRequired(event.callId, event.approval);
      return;
    }
    if (event.kind === 'questionRequired') {
      applyQuestionRequired(event.callId, event.questions);
      return;
    }
    if (event.kind === 'limitReached') {
      updateAssistant((assistant) => ({ ...assistant, limitReached: true }));
      return;
    }
    if (event.kind === 'turnFinished') {
      const closing = event.turnId === currentTurnRef.current;
      noteFinished(event.turnId);
      if (closing) finishAssistant();
      return;
    }
    if (event.kind === 'error') {
      if (event.turnId <= finishedTurnRef.current) return;
      errorNotifiedRef.current = true;
      message.error(event.message);
    }
  };
  handleEventRef.current = handleEvent;

  const modelRequest = (): AgentModelParamsDto | undefined => {
    const option = modelOptions.find((item) => item.value === modelValue);
    if (!option) return undefined;
    const model = findProviderModel(settings.items, option.providerId, option.modelId);
    const reasoning = resolveChatReasoning(model, reasoningValue);
    return {
      providerId: option.providerId,
      model: option.modelId,
      reasoningEnabled: reasoning.reasoningEnabled,
      reasoningEffort: reasoning.reasoningEffort,
      maxOutputTokens: model?.maxOutputTokens ?? null,
    };
  };

  const enqueue = (task: () => Promise<void>) => {
    const run = sendChainRef.current.then(task, task);
    sendChainRef.current = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  };

  const ensureSubscribed = () => {
    if (!subscribedRef.current) {
      const pending = subscribeAgent(sessionIdRef.current, (event) =>
        handleEventRef.current(event),
      ).catch((error: unknown) => {
        // 失败后丢掉这次订阅，下次发送才能重新订上事件流
        if (subscribedRef.current === pending) {
          subscribedRef.current = undefined;
        }
        throw error;
      });
      subscribedRef.current = pending;
    }
    return subscribedRef.current;
  };

  /** 发送用户消息或执行中插话；返回是否已收下输入，未收下时输入区保留草稿 */
  const send = async (raw: string): Promise<boolean> => {
    const input = raw.trim();
    if (!input) return false;
    const requestMode = modeRef.current;
    const request = modelRequest();
    if (!request) {
      message.warning('请先选择模型，或在设置中添加供应商');
      return false;
    }
    const workspace = workspaceRef.current;
    if (!workspace) {
      message.warning('请先选择工作区');
      return false;
    }

    const asSteer = runningRef.current;
    const steerId = createChatId();
    const endsQuestion = Boolean(pendingQuestionRef.current);
    const waitingApproval = messagesRef.current.some(
      (item) =>
        item.role === 'assistant' &&
        item.parts.some((part) => part.kind === 'tool' && part.approvalStatus === 'pending'),
    );
    if (asSteer) {
      setMessages((current) => [
        ...current,
        {
          id: steerId,
          role: 'system',
          steerId,
          content: input,
          status: 'queued',
          waitingApproval,
          endsQuestion,
          streaming: false,
        },
      ]);
    } else {
      errorNotifiedRef.current = false;
      setRunningMode(requestMode);
      setMessages((current) => [
        ...current,
        { id: createChatId(), role: 'user', content: input, streaming: false },
        newAssistant(Date.now()),
      ]);
    }
    sendingRef.current += 1;
    syncRunning();

    await enqueue(async () => {
      try {
        await ensureSubscribed();
        if (asSteer) {
          const steer = messagesRef.current.find(
            (item) => item.role === 'system' && item.steerId === steerId,
          );
          if (steer?.role === 'system' && steer.status === 'discarded') return;
          const result = await steerAgent({
            sessionId: sessionIdRef.current,
            steerId,
            turnId: currentTurnRef.current,
            input,
            ...request,
            workspaceId: workspace,
            mode: requestMode,
          });
          noteTurn(result.turnId);
          if (result.outcome === 'discarded') {
            applySteerDiscarded([steerId]);
          }
          if (result.outcome === 'started') {
            setMessages((current) =>
              current.flatMap((item): ChatMessage[] =>
                item.role === 'system' && item.steerId === steerId
                  ? [
                      { id: item.id, role: 'user', content: item.content, streaming: false },
                      newAssistant(Date.now()),
                    ]
                  : [item],
              ),
            );
          }
          if (cancelRequestedRef.current && result.outcome === 'started') {
            cancelRequestedRef.current = false;
            await cancelAgent(sessionIdRef.current, result.turnId);
          }
          return;
        }
        const accepted = await startAgent({
          sessionId: sessionIdRef.current,
          input,
          ...request,
          workspaceId: workspace,
          mode: requestMode,
        });
        noteTurn(accepted.turnId);
        if (cancelRequestedRef.current) {
          cancelRequestedRef.current = false;
          await cancelAgent(sessionIdRef.current, accepted.turnId);
        }
      } catch (error) {
        cancelRequestedRef.current = false;
        if (!errorNotifiedRef.current) {
          message.error(toErrorMessage(error));
        }
        if (asSteer) {
          const originalStillRunning = currentTurnRef.current > finishedTurnRef.current;
          if (originalStillRunning) {
            applySteerDiscarded([steerId]);
          } else {
            setMessages((current) =>
              current.map((item) =>
                item.role === 'system' && item.steerId === steerId
                  ? { id: item.id, role: 'user', content: item.content, streaming: false }
                  : item,
              ),
            );
            finishAssistant();
          }
        } else {
          discardQueuedSteers();
          if (currentTurnRef.current > finishedTurnRef.current) {
            noteFinished(currentTurnRef.current);
          }
          finishAssistant();
        }
      } finally {
        sendingRef.current -= 1;
        syncRunning();
      }
    });
    return true;
  };

  // 消息区按引用比较发送函数；始终调用最新的 send，避免闭包里的模型选择过期
  const sendRef = useRef(send);
  useEffect(() => {
    sendRef.current = send;
  });
  const stableSend = useCallback((input: string) => sendRef.current(input), []);

  useEffect(() => {
    void ensureSubscribed().catch(() => undefined);
  }, []);

  // 输入区按引用比较取消函数；通过 ref 读取最新的提示实例，保持引用稳定
  const messageRef = useRef(message);
  useEffect(() => {
    messageRef.current = message;
  });
  const cancel = useCallback(async () => {
    if (!runningRef.current) return;
    const turn = currentTurnRef.current;
    if (turn > finishedTurnRef.current) {
      try {
        await cancelAgent(sessionIdRef.current, turn);
      } catch (error) {
        messageRef.current.error(toErrorMessage(error));
      }
      return;
    }
    cancelRequestedRef.current = true;
  }, []);

  /** 计划卡上的显式执行；不新增用户气泡，由同一主 agent 接续计划。 */
  const executePlan = async (planId: string): Promise<boolean> => {
    if (runningRef.current) return false;
    const request = modelRequest();
    if (!request) {
      message.warning('请先选择模型，或在设置中添加供应商');
      return false;
    }
    setMode('execute');
    errorNotifiedRef.current = false;
    setRunningMode('execute');
    setExecutingPlanId(planId);
    setMessages((current) => [...current, newAssistant(Date.now())]);
    sendingRef.current += 1;
    syncRunning();
    let acceptedTurn: number | undefined;
    await enqueue(async () => {
      try {
        await ensureSubscribed();
        const accepted = await executeAgentPlan({
          sessionId: sessionIdRef.current,
          planId,
          ...request,
        });
        acceptedTurn = accepted.turnId;
        executingTurnRef.current = accepted.turnId;
        noteTurn(accepted.turnId);
        if (cancelRequestedRef.current) {
          cancelRequestedRef.current = false;
          await cancelAgent(sessionIdRef.current, accepted.turnId);
        }
      } catch (error) {
        cancelRequestedRef.current = false;
        if (!errorNotifiedRef.current) {
          message.error(toErrorMessage(error));
        }
        discardQueuedSteers();
        if (currentTurnRef.current > finishedTurnRef.current) {
          noteFinished(currentTurnRef.current);
        }
        finishAssistant();
        setExecutingPlanId(undefined);
      } finally {
        sendingRef.current -= 1;
        syncRunning();
      }
    });
    return acceptedTurn !== undefined;
  };
  /** 打开前重新读取本机文件状态，正文被外部删除时同步更新计划卡。 */
  const loadPlan = async (planId: string): Promise<PlanDto | undefined> => {
    try {
      const detail = await getAgentPlan(sessionIdRef.current, planId);
      setPlans((current) => {
        if (detail.plan.status === 'completed' || detail.plan.status === 'discarded') {
          return current.filter((plan) => plan.id !== planId);
        }
        return [
          ...current.filter((plan) => plan.workspaceId !== detail.plan.workspaceId),
          detail.plan,
        ];
      });
      return detail.plan;
    } catch (error) {
      message.error(toErrorMessage(error));
      return undefined;
    }
  };

  const approve = async (callId: string, decision: ApprovalDecision) => {
    const decidedAt = Date.now();
    // 先落下决定，避免批准返回前工具已经结束，完成事件仍按等待审批处理
    updateToolPart(callId, (part) => {
      if (decision === 'allow') {
        // 工具若已结束，只补上允许，不能把完成状态改回执行中
        if (part.endedAt != null) return { ...part, approvalStatus: 'allowed' };
        return {
          ...part,
          approvalStatus: 'allowed',
          toolStatus: 'loading',
          startedAt: decidedAt,
          endedAt: null,
        };
      }
      return {
        ...part,
        approvalStatus: 'denied',
        toolStatus: 'error',
        endedAt: part.endedAt ?? decidedAt,
      };
    });
    try {
      await approveAgent(sessionIdRef.current, callId, decision);
    } catch (error) {
      updateToolPart(callId, (part) => {
        if (decision === 'allow' && part.approvalStatus === 'allowed' && part.endedAt == null) {
          return { ...part, approvalStatus: 'pending', toolStatus: 'loading' };
        }
        if (decision === 'deny' && part.approvalStatus === 'denied' && part.output == null) {
          return { ...part, approvalStatus: 'pending', toolStatus: 'loading', endedAt: null };
        }
        return part;
      });
      message.error(toErrorMessage(error));
    }
  };

  const updateQuestionDraft = (index: number, patch: Partial<QuestionDraft>) => {
    setQuestionDrafts(
      questionDraftsRef.current.map((draft, current) =>
        current === index ? { ...draft, ...patch } : draft,
      ),
    );
  };

  /** 提问卡点「继续」：提交全部题目的作答并关闭卡片 */
  const submitQuestionAnswers = async (): Promise<boolean> => {
    const pending = pendingQuestionRef.current;
    if (!pending) return false;
    const answers = questionDraftsRef.current.map((draft, index) => draftToAnswer(draft, index));
    try {
      await answerAgent(sessionIdRef.current, pending.callId, answers);
      updateToolPart(pending.callId, (part) => ({
        ...part,
        questionAnswers: answers,
        questionEndedByMessage: false,
      }));
      clearQuestion();
      return true;
    } catch (error) {
      message.error(toErrorMessage(error));
      return false;
    }
  };

  const approveRef = useRef(approve);
  useEffect(() => {
    approveRef.current = approve;
  });
  const stableApprove = useCallback(
    (callId: string, decision: ApprovalDecision) => approveRef.current(callId, decision),
    [],
  );

  const setCascaderValue = useCallback((path: string[] | undefined) => {
    if (!path?.length) {
      setSelectedModel(null);
      setSelectedReasoning(undefined);
      return;
    }
    setSelectedModel(path[0] ?? null);
    setSelectedReasoning(path[1] as ReasoningTier | undefined);
  }, []);

  return {
    messages,
    running,
    runningMode,
    mode,
    setMode,
    pendingQuestion,
    questionDrafts,
    updateQuestionDraft,
    submitQuestionAnswers,
    approve: stableApprove,
    plans: plans.filter((plan) => plan.workspaceId === workspaceId),
    executingPlanId,
    workspaceId,
    selectWorkspace,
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
    setCascaderValue,
    send: stableSend,
    executePlan,
    loadPlan,
    cancel,
  };
}

export type AgentChatController = ReturnType<typeof useAgentChat>;
