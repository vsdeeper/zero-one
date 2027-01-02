import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { App } from 'antd';
import { useProvidersSettings } from '@/components/model-providers';
import {
  answerAgent,
  approveAgent,
  cancelAgent,
  executeAgentPlan,
  getAgentPlan,
  getAgentSession,
  getAgentUsage,
  listAgentItems,
  openAgentWorkspace,
  startAgent,
  steerAgent,
  subscribeAgent,
  toErrorMessage,
  updateAgentSession,
  type AgentEventDto,
  type AgentModelParamsDto,
  type AgentSessionDto,
  type AgentUsageDto,
  type ApprovalDto,
  type ApprovalDecision,
  type ApprovalStatusDto,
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
  hasInterruptedTools,
  itemsToMessages,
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
import { emptySessionRuntime, type SessionRuntime } from './session-runtime';
import type {
  AssistantChatMessage,
  ChatMessage,
  ChatPart,
  ChatPartKind,
  QuestionDraft,
} from '../types';

type FieldRef<T> = { current: T };

/** 把会话运行时上的字段收成与 useRef 相同的读写口，事件处理仍走 `.current` */
function fieldRef<K extends keyof SessionRuntime>(
  runtimes: { current: Map<string, SessionRuntime> },
  sessionIdOf: () => string,
  key: K,
  fallback: SessionRuntime[K],
): FieldRef<SessionRuntime[K]> {
  return {
    get current() {
      const id = sessionIdOf();
      const runtime = id ? runtimes.current.get(id) : undefined;
      return runtime ? runtime[key] : fallback;
    },
    set current(value) {
      const id = sessionIdOf();
      if (!id) return;
      let runtime = runtimes.current.get(id);
      if (!runtime) {
        runtime = emptySessionRuntime();
        runtimes.current.set(id, runtime);
      }
      runtime[key] = value;
    },
  };
}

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
function closeStreamingAssistant(
  message: AssistantChatMessage,
  now: number,
  interrupted = false,
): AssistantChatMessage {
  const parts = closeAssistantParts(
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
  );
  return {
    ...message,
    parts,
    streaming: false,
    endedAt: Math.max(now, message.startedAt),
    interrupted: interrupted || message.interrupted || hasInterruptedTools(parts),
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
  const sessionIdRef = useRef('');
  const boundSessionRef = useRef<{ workspaceId: string; sessionId: string } | undefined>(undefined);
  const sessionReadyRef = useRef(false);
  const runtimesRef = useRef(new Map<string, SessionRuntime>());
  const processingSessionRef = useRef<string | undefined>(undefined);
  const subscribedRef = useRef(new Map<string, Promise<void>>());
  /** 打开会话时先收下事件，等历史和状态落地后再按序号重放；owner 是当前这次打开的代次 */
  const openingEventsRef = useRef(new Map<string, { owner: number; events: AgentEventDto[] }>());
  const openGenerationRef = useRef(0);
  const userPrefsDirtyRef = useRef(false);
  const [storeEpoch, setStoreEpoch] = useState(0);
  const activeSessionId = () => processingSessionRef.current || sessionIdRef.current;
  const viewingCurrent = () =>
    !processingSessionRef.current || processingSessionRef.current === sessionIdRef.current;
  const runtimeOf = (sessionId: string) => {
    let runtime = runtimesRef.current.get(sessionId);
    if (!runtime) {
      runtime = emptySessionRuntime();
      runtimesRef.current.set(sessionId, runtime);
    }
    return runtime;
  };
  const [hasMoreHistory, setHasMoreHistoryState] = useState(false);
  const [usage, setUsageState] = useState<AgentUsageDto>();
  // 同步挡住 loading 生效前的重复提交；running 只驱动界面
  const runningRef = {
    get current() {
      return sendingRef.current > 0 || currentTurnRef.current > finishedTurnRef.current;
    },
  };
  const errorNotifiedRef = fieldRef(runtimesRef, activeSessionId, 'errorNotified', false);
  // 已知最新轮次与已结束的最新轮次都只增不减，命令返回和事件谁先到结果都一样
  const currentTurnRef = fieldRef(runtimesRef, activeSessionId, 'currentTurn', 0);
  const finishedTurnRef = fieldRef(runtimesRef, activeSessionId, 'finishedTurn', 0);
  const sendingRef = fieldRef(runtimesRef, activeSessionId, 'sending', 0);
  // 命令返回前点了取消：先停已知轮次，新轮次登记后再停
  const cancelRequestedRef = fieldRef(runtimesRef, activeSessionId, 'cancelRequested', false);
  // 发送与执行计划共用一个队列，等上一条命令受理后再发下一条
  const sendChainRef = useRef(Promise.resolve());
  const executingTurnRef = fieldRef(runtimesRef, activeSessionId, 'executingTurn', undefined);
  const [messages, setMessagesState] = useState<ChatMessage[]>([]);
  const messagesRef = useRef<ChatMessage[]>([]);
  const setMessages = (update: ChatMessage[] | ((current: ChatMessage[]) => ChatMessage[])) => {
    const id = activeSessionId();
    const current = id ? runtimeOf(id).messages : messagesRef.current;
    const next = typeof update === 'function' ? update(current) : update;
    if (id) runtimeOf(id).messages = next;
    if (viewingCurrent()) {
      messagesRef.current = next;
      setMessagesState(next);
    }
  };
  const [running, setRunningState] = useState(false);
  const [pendingQuestion, setPendingQuestionState] = useState<{
    callId: string;
    questions: QuestionDto[];
  }>();
  const pendingQuestionRef = fieldRef(runtimesRef, activeSessionId, 'pendingQuestion', undefined);
  const setPendingQuestion = (value: typeof pendingQuestion) => {
    pendingQuestionRef.current = value;
    if (viewingCurrent()) setPendingQuestionState(value);
  };
  const [questionDrafts, setQuestionDraftsState] = useState<QuestionDraft[]>([]);
  const questionDraftsRef = fieldRef(runtimesRef, activeSessionId, 'questionDrafts', []);
  const setQuestionDrafts = (value: QuestionDraft[]) => {
    questionDraftsRef.current = value;
    if (viewingCurrent()) setQuestionDraftsState(value);
  };
  const [mode, setModeState] = useState<RunMode>('execute');
  const modeRef = fieldRef(runtimesRef, activeSessionId, 'mode', 'execute');
  const setMode = useCallback((next: RunMode) => {
    modeRef.current = next;
    setModeState(next);
    userPrefsDirtyRef.current = true;
  }, []);
  const [runningMode, setRunningModeState] = useState<RunMode>();
  const runningModeRef = fieldRef(runtimesRef, activeSessionId, 'runningMode', undefined);
  const setRunningMode = (value: RunMode | undefined) => {
    runningModeRef.current = value;
    if (viewingCurrent()) setRunningModeState(value);
  };
  const [plans, setPlansState] = useState<PlanDto[]>([]);
  const plansRef = fieldRef(runtimesRef, activeSessionId, 'plans', []);
  const setPlans = (update: PlanDto[] | ((current: PlanDto[]) => PlanDto[])) => {
    const id = activeSessionId();
    const current = id ? runtimeOf(id).plans : plansRef.current;
    const next = typeof update === 'function' ? update(current) : update;
    plansRef.current = next;
    if (viewingCurrent()) setPlansState(next);
  };
  const [executingPlanId, setExecutingPlanIdState] = useState<string>();
  const executingPlanIdRef = fieldRef(runtimesRef, activeSessionId, 'executingPlanId', undefined);
  const setExecutingPlanId = (value: string | undefined) => {
    executingPlanIdRef.current = value;
    if (viewingCurrent()) setExecutingPlanIdState(value);
  };
  const [workspaceId, setWorkspaceId] = useState<string>();
  const workspaceRef = useRef<string | undefined>(undefined);
  const [sessionTitle, setSessionTitleState] = useState<string>();
  const [sessionReady, setSessionReadyState] = useState(false);
  const [openFailed, setOpenFailed] = useState(false);
  const setSessionReady = (value: boolean) => {
    sessionReadyRef.current = value;
    setSessionReadyState(value);
  };
  // undefined：尚未手选，跟默认模型；null：用户点了清空
  const [selectedModel, setSelectedModelState] = useState<string | null>();
  const selectedModelRef = fieldRef(runtimesRef, activeSessionId, 'selectedModel', undefined);
  const setSelectedModel = (value: string | null | undefined) => {
    selectedModelRef.current = value;
    if (viewingCurrent()) setSelectedModelState(value);
  };
  // undefined：尚未手选档位，跟默认 high
  const [selectedReasoning, setSelectedReasoningState] = useState<ReasoningTier>();
  const selectedReasoningRef = fieldRef(
    runtimesRef,
    activeSessionId,
    'selectedReasoning',
    undefined,
  );
  const setSelectedReasoning = (value: ReasoningTier | undefined) => {
    selectedReasoningRef.current = value;
    if (viewingCurrent()) setSelectedReasoningState(value);
  };
  const changeSelectedReasoning = (value: ReasoningTier | undefined) => {
    setSelectedReasoning(value);
    userPrefsDirtyRef.current = true;
  };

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

  const withBoundSession = <T>(sessionId: string, run: () => T): T => {
    const previous = processingSessionRef.current;
    processingSessionRef.current = sessionId;
    try {
      return run();
    } finally {
      processingSessionRef.current = previous;
    }
  };

  const contextWindowOf = (sessionId: string) => {
    const runtime = runtimesRef.current.get(sessionId);
    const options = listChatModelOptions(settings.items);
    const selected =
      runtime?.selectedModel === null
        ? undefined
        : runtime?.selectedModel && options.some((item) => item.value === runtime.selectedModel)
          ? runtime.selectedModel
          : pickDefaultModelValue(options);
    const option = options.find((item) => item.value === selected);
    if (!option) return null;
    return (
      findProviderModel(settings.items, option.providerId, option.modelId)?.contextWindow ?? null
    );
  };

  const refreshUsage = useCallback(
    async (sessionId: string) => {
      try {
        const next = await getAgentUsage(sessionId, contextWindowOf(sessionId));
        const usageValue = next.inputTokens == null ? undefined : next;
        runtimeOf(sessionId).usage = usageValue;
        if (sessionId === sessionIdRef.current) setUsageState(usageValue);
      } catch {
        // 用量读取失败不影响对话
      }
    },
    [settings.items],
  );

  const applyRuntimeToView = (runtime: SessionRuntime) => {
    messagesRef.current = runtime.messages;
    setMessagesState(runtime.messages);
    setHasMoreHistoryState(runtime.hasMoreHistory);
    setUsageState(runtime.usage);
    const nextRunning = runtime.sending > 0 || runtime.currentTurn > runtime.finishedTurn;
    setRunningState(nextRunning);
    setPendingQuestionState(runtime.pendingQuestion);
    setQuestionDraftsState(runtime.questionDrafts);
    setModeState(runtime.mode);
    setRunningModeState(runtime.runningMode);
    setPlansState(runtime.plans);
    setExecutingPlanIdState(runtime.executingPlanId);
    setSelectedModelState(runtime.selectedModel);
    setSelectedReasoningState(runtime.selectedReasoning);
    setSessionTitleState(runtime.title);
  };

  const persistUserPrefs = () => {
    const binding = boundSessionRef.current;
    const request = modelRequestRef.current?.();
    if (!sessionReadyRef.current || !binding) return;
    void updateAgentSession({
      sessionId: binding.sessionId,
      providerId: request?.providerId ?? null,
      model: request?.model ?? null,
      mode: modeRef.current,
      reasoningEnabled: request?.reasoningEnabled ?? false,
      reasoningEffort: request?.reasoningEffort ?? null,
    }).catch(() => undefined);
  };

  const persistSessionPrefs = (session: {
    id: string;
    mode: RunMode;
    providerId: string | null;
    model: string | null;
    reasoningEnabled: boolean;
    reasoningEffort: string | null;
  }) => {
    const runtime = runtimeOf(session.id);
    runtime.mode = session.mode;
    if (session.providerId && session.model) {
      runtime.selectedModel = `${session.providerId}::${session.model}`;
    } else {
      runtime.selectedModel = undefined;
    }
    if (session.reasoningEffort) {
      runtime.selectedReasoning = session.reasoningEffort as ReasoningTier;
    } else if (!session.reasoningEnabled) {
      runtime.selectedReasoning = 'off';
    } else {
      runtime.selectedReasoning = undefined;
    }
  };

  const applyPendingSnapshot = (runtime: SessionRuntime, session: AgentSessionDto) => {
    if (session.pendingApproval) {
      const pending = session.pendingApproval;
      runtime.messages = runtime.messages.map((message) => {
        if (message.role !== 'assistant') return message;
        return {
          ...message,
          parts: message.parts.map((part) =>
            part.kind === 'tool' && part.callId === pending.callId
              ? {
                  ...part,
                  approval: pending.approval,
                  approvalStatus: 'pending' as const,
                  toolStatus: 'loading' as const,
                }
              : part,
          ),
        };
      });
    }
    if (session.pendingQuestion) {
      const pending = session.pendingQuestion;
      if (runtime.pendingQuestion?.callId !== pending.callId) {
        runtime.questionDrafts = emptyQuestionDrafts(pending.questions);
      }
      runtime.pendingQuestion = { callId: pending.callId, questions: pending.questions };
      runtime.messages = runtime.messages.map((message) => {
        if (message.role !== 'assistant') return message;
        return {
          ...message,
          parts: message.parts.map((part) =>
            part.kind === 'tool' && part.callId === pending.callId
              ? { ...part, questions: pending.questions }
              : part,
          ),
        };
      });
      return;
    }
    runtime.pendingQuestion = undefined;
    runtime.questionDrafts = [];
  };

  const applyTurnSnapshot = (
    runtime: SessionRuntime,
    session: { activeTurn: number | null; lastTurn: number },
  ) => {
    if (session.activeTurn != null) {
      runtime.currentTurn = Math.max(runtime.currentTurn, session.activeTurn);
      runtime.finishedTurn = Math.max(runtime.finishedTurn, session.activeTurn - 1);
      return;
    }
    runtime.currentTurn = Math.max(runtime.currentTurn, session.lastTurn);
    runtime.finishedTurn = Math.max(runtime.finishedTurn, session.lastTurn);
  };

  const claimOpening = (sessionId: string, owner: number) => {
    const existing = openingEventsRef.current.get(sessionId);
    if (existing) {
      existing.owner = owner;
      return existing;
    }
    const created = { owner, events: [] as AgentEventDto[] };
    openingEventsRef.current.set(sessionId, created);
    return created;
  };

  /** 只有当前打开代次能释放缓冲；被更新的打开接管后，旧的一次不能删掉新缓冲 */
  const releaseOpening = (sessionId: string, owner: number) => {
    const current = openingEventsRef.current.get(sessionId);
    if (!current || current.owner !== owner) return undefined;
    openingEventsRef.current.delete(sessionId);
    return current.events;
  };

  const replayOpening = (events: AgentEventDto[]) => {
    events
      .slice()
      .sort((left, right) => (left.seq ?? 0) - (right.seq ?? 0))
      .forEach((event) => handleEventRef.current(event));
  };

  const abandonOpening = (sessionId: string, owner: number) => {
    const buffered = releaseOpening(sessionId, owner);
    if (!buffered) return;
    // 已缓存会话的界面还在，打开中断后要把期间事件补回去
    if (runtimeOf(sessionId).loaded) replayOpening(buffered);
  };

  const openWorkspace = useCallback(
    async (id?: string, forceReload = false) => {
      const generation = ++openGenerationRef.current;
      setSessionReady(false);
      setOpenFailed(false);
      boundSessionRef.current = undefined;
      userPrefsDirtyRef.current = false;
      let openingSessionId: string | undefined;
      // 重开当前会话时，打开命令返回前旧订阅仍可能送来事件，先按当前会话收下
      const previousSessionId = sessionIdRef.current;
      if (previousSessionId) claimOpening(previousSessionId, generation);
      try {
        const opened = await openAgentWorkspace(id);
        openingSessionId = opened.id;
        if (generation !== openGenerationRef.current) {
          if (previousSessionId) abandonOpening(previousSessionId, generation);
          return opened.workspaceId;
        }
        if (previousSessionId && previousSessionId !== opened.id) {
          abandonOpening(previousSessionId, generation);
        }
        const runtime = runtimeOf(opened.id);
        const cached = !forceReload && runtime.loaded;
        claimOpening(opened.id, generation);
        try {
          await subscribeAgent(opened.id, (event) => handleEventRef.current(event));
          subscribedRef.current.set(opened.id, Promise.resolve());
        } catch {
          // 订阅失败时仍打开会话，发送时再订一次
          subscribedRef.current.delete(opened.id);
        }
        if (generation !== openGenerationRef.current) {
          abandonOpening(opened.id, generation);
          return opened.workspaceId;
        }
        if (!cached) {
          const page = await listAgentItems(opened.id);
          if (generation !== openGenerationRef.current) {
            abandonOpening(opened.id, generation);
            return opened.workspaceId;
          }
          runtime.messages = itemsToMessages(page.items, page.activeTurn);
          for (const steer of page.queuedSteers ?? []) {
            const exists = runtime.messages.some(
              (item) =>
                (item.role === 'system' && item.steerId === steer.steerId) ||
                (item.role === 'user' && item.id === steer.steerId),
            );
            if (exists) continue;
            runtime.messages.push({
              id: steer.steerId,
              role: 'system',
              steerId: steer.steerId,
              content: steer.text,
              status: 'queued',
              waitingApproval: steer.waitingApproval,
              endsQuestion: steer.endsQuestion,
              streaming: false,
            });
          }
          runtime.historyCursor = page.items[0]?.seq;
          runtime.hasMoreHistory = page.hasMore;
          runtime.lastSeq = page.historySeq ?? 0;
          runtime.loaded = true;
          // 重放前只对齐历史页上的轮次，避免提前切到下一轮而丢掉上一轮尾部事件
          if (page.activeTurn != null) {
            runtime.currentTurn = Math.max(runtime.currentTurn, page.activeTurn);
            runtime.finishedTurn = Math.max(runtime.finishedTurn, page.activeTurn - 1);
          }
        }
        const session = await getAgentSession(opened.workspaceId);
        if (generation !== openGenerationRef.current) {
          abandonOpening(opened.id, generation);
          return opened.workspaceId;
        }
        runtime.title = session.title?.trim() || undefined;
        if (!cached) {
          persistSessionPrefs(session);
          runtime.plans = session.currentPlan ? [session.currentPlan] : [];
        } else if (session.currentPlan) {
          runtime.plans = [
            ...runtime.plans.filter(
              (plan) => plan.workspaceId !== session.currentPlan?.workspaceId,
            ),
            session.currentPlan,
          ];
        }
        applyPendingSnapshot(runtime, session);
        const buffered = releaseOpening(opened.id, generation) ?? [];
        replayOpening(buffered);
        applyTurnSnapshot(runtime, session);
        await refreshUsage(session.id);
        if (generation !== openGenerationRef.current) return session.workspaceId;
        // 打开完成后再切界面，避免消息区停在半新半旧状态
        sessionIdRef.current = session.id;
        workspaceRef.current = session.workspaceId;
        setWorkspaceId(session.workspaceId);
        applyRuntimeToView(runtime);
        boundSessionRef.current = { workspaceId: session.workspaceId, sessionId: session.id };
        setSessionReady(true);
        setOpenFailed(false);
        return session.workspaceId;
      } catch (error) {
        if (openingSessionId) abandonOpening(openingSessionId, generation);
        else if (previousSessionId) abandonOpening(previousSessionId, generation);
        if (generation === openGenerationRef.current) {
          setSessionReady(false);
          setOpenFailed(true);
          message.error(toErrorMessage(error));
        }
        return undefined;
      }
    },
    [message, refreshUsage],
  );

  const selectWorkspace = useCallback(
    (id: string | undefined) => {
      if (!id) return;
      void openWorkspace(id);
    },
    [openWorkspace],
  );

  const reloadFromStore = useCallback(() => {
    runtimesRef.current.clear();
    subscribedRef.current.clear();
    setSessionReady(false);
    boundSessionRef.current = undefined;
    setStoreEpoch((value) => value + 1);
  }, []);

  useEffect(() => {
    void openWorkspace();
  }, [openWorkspace, storeEpoch]);

  const loadMoreHistory = useCallback(async () => {
    const binding = boundSessionRef.current;
    if (!sessionReadyRef.current || !binding) return;
    const sessionId = binding.sessionId;
    const runtime = runtimeOf(sessionId);
    const beforeSeq = runtime.historyCursor;
    if (beforeSeq == null || !runtime.hasMoreHistory) return;
    const page = await listAgentItems(sessionId, beforeSeq);
    withBoundSession(sessionId, () => {
      const current = runtimeOf(sessionId);
      current.messages = [
        ...itemsToMessages(
          page.items,
          current.currentTurn > current.finishedTurn ? current.currentTurn : null,
        ),
        ...current.messages,
      ];
      current.historyCursor = page.items[0]?.seq ?? beforeSeq;
      current.hasMoreHistory = page.hasMore;
      if (sessionIdRef.current === sessionId) {
        messagesRef.current = current.messages;
        setMessagesState(current.messages);
        setHasMoreHistoryState(current.hasMoreHistory);
      }
    });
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
        endedAt: null,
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
      return { ...assistant, streaming: true, endedAt: null, parts: [...parts, part] };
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

  const applyApprovalResolved = (callId: string, status: ApprovalStatusDto) => {
    const decidedAt = Date.now();
    updateToolPart(callId, (part) => {
      if (status === 'allowed') {
        // 本地点击已经落下允许时，重放同一结果不能把完成态改回执行中
        if (part.approvalStatus === 'allowed') return part;
        if (part.endedAt != null) return { ...part, approvalStatus: 'allowed' };
        return {
          ...part,
          approvalStatus: 'allowed',
          toolStatus: 'loading',
          startedAt: decidedAt,
          endedAt: null,
        };
      }
      if (status === 'denied') {
        if (part.approvalStatus === 'denied') return part;
        return {
          ...part,
          approvalStatus: 'denied',
          toolStatus: 'error',
          endedAt: part.endedAt ?? decidedAt,
        };
      }
      if (status === 'cancelled') {
        if (part.approvalStatus === 'cancelled') return part;
        return {
          ...part,
          approvalStatus: 'cancelled',
          toolStatus: 'error',
          output: part.output ?? '已取消',
          endedAt: part.endedAt ?? decidedAt,
        };
      }
      return part;
    });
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

  const finishAssistant = (cancelled = false) => {
    const now = Date.now();
    setMessages((current) =>
      current.map((item) => {
        if (item.role !== 'assistant') return item;
        const unfinished = item.parts.some(
          (part) => part.kind === 'tool' && part.toolStatus === 'loading',
        );
        // 历史还原后的助手消息 streaming 为 false，仍要把未完成工具收掉，避免标题一直闪
        if (!item.streaming && !unfinished) {
          return cancelled ? { ...item, interrupted: true } : item;
        }
        return closeStreamingAssistant(item, now, cancelled || unfinished);
      }),
    );
    clearQuestion();
    syncRunning();
  };

  const syncRunning = () => {
    const next = sendingRef.current > 0 || currentTurnRef.current > finishedTurnRef.current;
    if (viewingCurrent()) setRunningState(next);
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
    setMessages((current) => {
      const exists = current.some(
        (item) =>
          (item.role === 'system' && item.steerId === event.steerId) ||
          (item.role === 'user' && item.id === event.steerId),
      );
      if (!exists) {
        return [
          ...current,
          {
            id: event.steerId,
            role: 'system',
            steerId: event.steerId,
            content: event.text,
            status: 'queued',
            waitingApproval: event.waitingApproval,
            endsQuestion: event.endsQuestion,
            streaming: false,
          },
        ];
      }
      return current.map((item) =>
        item.role === 'system' && item.steerId === event.steerId
          ? {
              ...item,
              waitingApproval: event.waitingApproval,
              endsQuestion: event.endsQuestion,
            }
          : item,
      );
    });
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
    if (event.agentId !== MAIN_AGENT_ID) return;
    const opening = openingEventsRef.current.get(event.sessionId);
    if (opening) {
      opening.events.push(event);
      return;
    }
    const runtime = runtimeOf(event.sessionId);
    if (typeof event.seq === 'number' && event.seq <= runtime.lastSeq) return;
    processingSessionRef.current = event.sessionId;
    try {
      handleSessionEvent(event);
      if (typeof event.seq === 'number' && event.seq > runtime.lastSeq) {
        runtime.lastSeq = event.seq;
      }
    } finally {
      processingSessionRef.current = undefined;
    }
  };

  const handleSessionEvent = (event: AgentEventDto) => {
    if (event.kind === 'titleUpdated') {
      const title = event.title.trim();
      runtimeOf(event.sessionId).title = title || undefined;
      if (viewingCurrent() && sessionReadyRef.current) {
        setSessionTitleState(title || undefined);
      }
      return;
    }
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
      if (pendingQuestionRef.current?.callId === event.callId) clearQuestion();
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
    if (event.kind === 'approvalResolved') {
      applyApprovalResolved(event.callId, event.status);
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
      if (closing) finishAssistant(event.cancelled);
      return;
    }
    if (event.kind === 'usage') {
      const usageValue =
        event.usage.inputTokens == null
          ? undefined
          : { ...event.usage, contextWindow: contextWindowOf(event.sessionId) };
      runtimeOf(event.sessionId).usage = usageValue;
      if (event.sessionId === sessionIdRef.current) setUsageState(usageValue);
      return;
    }
    if (event.kind === 'error') {
      if (event.turnId <= finishedTurnRef.current) return;
      errorNotifiedRef.current = true;
      if (viewingCurrent()) message.error(event.message);
    }
  };
  handleEventRef.current = handleEvent;

  const modelRequestRef = useRef<() => AgentModelParamsDto | undefined>(() => undefined);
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
  modelRequestRef.current = modelRequest;

  useEffect(() => {
    if (!userPrefsDirtyRef.current || !sessionReady) return;
    persistUserPrefs();
    userPrefsDirtyRef.current = false;
  }, [mode, selectedModel, selectedReasoning, modelValue, reasoningValue, sessionReady]);

  const enqueue = (task: () => Promise<void>) => {
    const run = sendChainRef.current.then(task, task);
    sendChainRef.current = run.then(
      () => undefined,
      () => undefined,
    );
    return run;
  };

  const ensureSubscribed = (sessionId: string) => {
    const existing = subscribedRef.current.get(sessionId);
    if (existing) return existing;
    const pending = subscribeAgent(sessionId, (event) => handleEventRef.current(event))
      .then(() => undefined)
      .catch((error: unknown) => {
        // 失败后丢掉这次订阅，下次发送才能重新订上事件流
        if (subscribedRef.current.get(sessionId) === pending) {
          subscribedRef.current.delete(sessionId);
        }
        throw error;
      });
    subscribedRef.current.set(sessionId, pending);
    return pending;
  };

  /** 发送用户消息或执行中插话；返回是否已收下输入，未收下时输入区保留草稿 */
  const send = async (raw: string): Promise<boolean> => {
    const input = raw.trim();
    if (!input) return false;
    const binding = boundSessionRef.current;
    if (!sessionReadyRef.current || !binding) return false;
    const sessionId = binding.sessionId;
    const workspace = binding.workspaceId;
    const requestMode = modeRef.current;
    const request = modelRequest();
    if (!request) {
      message.warning('请先选择模型，或在设置中添加供应商');
      return false;
    }

    const steerId = createChatId();
    let asSteer = false;
    withBoundSession(sessionId, () => {
      asSteer = runningRef.current;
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
    });

    await enqueue(async () => {
      try {
        await ensureSubscribed(sessionId);
        if (asSteer) {
          let discarded = false;
          let turnId = 0;
          withBoundSession(sessionId, () => {
            const steer = runtimeOf(sessionId).messages.find(
              (item) => item.role === 'system' && item.steerId === steerId,
            );
            discarded = steer?.role === 'system' && steer.status === 'discarded';
            turnId = currentTurnRef.current;
          });
          if (discarded) return;
          const result = await steerAgent({
            sessionId,
            steerId,
            turnId,
            input,
            ...request,
            workspaceId: workspace,
            mode: requestMode,
          });
          let shouldCancel = false;
          withBoundSession(sessionId, () => {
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
              shouldCancel = true;
            }
          });
          if (shouldCancel) {
            await cancelAgent(sessionId, result.turnId);
          }
          return;
        }
        const accepted = await startAgent({
          sessionId,
          input,
          ...request,
          workspaceId: workspace,
          mode: requestMode,
        });
        let shouldCancel = false;
        withBoundSession(sessionId, () => {
          noteTurn(accepted.turnId);
          if (cancelRequestedRef.current) {
            cancelRequestedRef.current = false;
            shouldCancel = true;
          }
        });
        if (shouldCancel) {
          await cancelAgent(sessionId, accepted.turnId);
        }
      } catch (error) {
        withBoundSession(sessionId, () => {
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
              finishAssistant(true);
            }
          } else {
            discardQueuedSteers();
            if (currentTurnRef.current > finishedTurnRef.current) {
              noteFinished(currentTurnRef.current);
            }
            finishAssistant(true);
          }
        });
      } finally {
        withBoundSession(sessionId, () => {
          sendingRef.current -= 1;
          syncRunning();
        });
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

  // 输入区按引用比较取消函数；通过 ref 读取最新的提示实例，保持引用稳定
  const messageRef = useRef(message);
  useEffect(() => {
    messageRef.current = message;
  });
  const cancel = useCallback(async () => {
    const binding = boundSessionRef.current;
    if (!sessionReadyRef.current || !binding) return;
    const sessionId = binding.sessionId;
    let turn = 0;
    let running = false;
    let finished = 0;
    withBoundSession(sessionId, () => {
      running = runningRef.current;
      turn = currentTurnRef.current;
      finished = finishedTurnRef.current;
      if (running && turn <= finished) {
        cancelRequestedRef.current = true;
      }
    });
    if (!running) return;
    if (turn > finished) {
      try {
        await cancelAgent(sessionId, turn);
      } catch (error) {
        messageRef.current.error(toErrorMessage(error));
      }
    }
  }, []);

  /** 计划卡上的显式执行；不新增用户气泡，由同一主 agent 接续计划。 */
  const executePlan = async (planId: string): Promise<boolean> => {
    const binding = boundSessionRef.current;
    if (!sessionReadyRef.current || !binding) return false;
    const sessionId = binding.sessionId;
    let busy = false;
    withBoundSession(sessionId, () => {
      busy = runningRef.current;
    });
    if (busy) return false;
    const request = modelRequest();
    if (!request) {
      message.warning('请先选择模型，或在设置中添加供应商');
      return false;
    }
    setMode('execute');
    withBoundSession(sessionId, () => {
      errorNotifiedRef.current = false;
      setRunningMode('execute');
      setExecutingPlanId(planId);
      setMessages((current) => [...current, newAssistant(Date.now())]);
      sendingRef.current += 1;
      syncRunning();
    });
    let acceptedTurn: number | undefined;
    await enqueue(async () => {
      try {
        await ensureSubscribed(sessionId);
        const accepted = await executeAgentPlan({
          sessionId,
          planId,
          ...request,
        });
        acceptedTurn = accepted.turnId;
        let shouldCancel = false;
        withBoundSession(sessionId, () => {
          executingTurnRef.current = accepted.turnId;
          noteTurn(accepted.turnId);
          if (cancelRequestedRef.current) {
            cancelRequestedRef.current = false;
            shouldCancel = true;
          }
        });
        if (shouldCancel) {
          await cancelAgent(sessionId, accepted.turnId);
        }
      } catch (error) {
        withBoundSession(sessionId, () => {
          cancelRequestedRef.current = false;
          if (!errorNotifiedRef.current) {
            message.error(toErrorMessage(error));
          }
          discardQueuedSteers();
          if (currentTurnRef.current > finishedTurnRef.current) {
            noteFinished(currentTurnRef.current);
          }
          finishAssistant(true);
          setExecutingPlanId(undefined);
        });
      } finally {
        withBoundSession(sessionId, () => {
          sendingRef.current -= 1;
          syncRunning();
        });
      }
    });
    return acceptedTurn !== undefined;
  };
  /** 打开前重新读取本机文件状态，正文被外部删除时同步更新计划卡。 */
  const loadPlan = async (planId: string): Promise<PlanDto | undefined> => {
    const binding = boundSessionRef.current;
    if (!binding) return undefined;
    try {
      const detail = await getAgentPlan(binding.sessionId, planId);
      withBoundSession(binding.sessionId, () => {
        setPlans((current) => {
          if (detail.plan.status === 'completed' || detail.plan.status === 'discarded') {
            return current.filter((plan) => plan.id !== planId);
          }
          return [
            ...current.filter((plan) => plan.workspaceId !== detail.plan.workspaceId),
            detail.plan,
          ];
        });
      });
      return detail.plan;
    } catch (error) {
      message.error(toErrorMessage(error));
      return undefined;
    }
  };

  const approve = async (callId: string, decision: ApprovalDecision) => {
    const binding = boundSessionRef.current;
    if (!sessionReadyRef.current || !binding) return;
    const sessionId = binding.sessionId;
    const decidedAt = Date.now();
    // 先落下决定，避免批准返回前工具已经结束，完成事件仍按等待审批处理
    withBoundSession(sessionId, () => {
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
    });
    try {
      await approveAgent(sessionId, callId, decision);
    } catch (error) {
      withBoundSession(sessionId, () => {
        updateToolPart(callId, (part) => {
          if (decision === 'allow' && part.approvalStatus === 'allowed' && part.endedAt == null) {
            return { ...part, approvalStatus: 'pending', toolStatus: 'loading' };
          }
          if (decision === 'deny' && part.approvalStatus === 'denied' && part.output == null) {
            return { ...part, approvalStatus: 'pending', toolStatus: 'loading', endedAt: null };
          }
          return part;
        });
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
    const binding = boundSessionRef.current;
    if (!sessionReadyRef.current || !binding) return false;
    const sessionId = binding.sessionId;
    let pending: { callId: string; questions: QuestionDto[] } | undefined;
    let answers: ReturnType<typeof draftToAnswer>[] = [];
    withBoundSession(sessionId, () => {
      pending = pendingQuestionRef.current;
      answers = questionDraftsRef.current.map((draft, index) => draftToAnswer(draft, index));
    });
    if (!pending) return false;
    const callId = pending.callId;
    try {
      await answerAgent(sessionId, callId, answers);
      withBoundSession(sessionId, () => {
        updateToolPart(callId, (part) => ({
          ...part,
          questionAnswers: answers,
          questionEndedByMessage: false,
        }));
        clearQuestion();
      });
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
      userPrefsDirtyRef.current = true;
      return;
    }
    setSelectedModel(path[0] ?? null);
    setSelectedReasoning(path[1] as ReasoningTier | undefined);
    userPrefsDirtyRef.current = true;
  }, []);

  return {
    messages,
    usage,
    hasMoreHistory,
    loadMoreHistory,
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
    sessionTitle,
    sessionReady,
    openFailed,
    selectWorkspace,
    openWorkspace,
    modelOptions,
    modelValue,
    setSelectedModel: (value: string | null | undefined) => {
      setSelectedModel(value);
      setSelectedReasoning(undefined);
      userPrefsDirtyRef.current = true;
    },
    reasoningOptions,
    reasoningValue,
    setSelectedReasoning: changeSelectedReasoning,
    cascaderOptions,
    cascaderValue,
    setCascaderValue,
    send: stableSend,
    executePlan,
    loadPlan,
    cancel,
    reloadFromStore,
  };
}

export type AgentChatController = ReturnType<typeof useAgentChat>;
