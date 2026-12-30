import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { App } from 'antd';
import { useProvidersSettings } from '@/components/model-providers';
import {
  answerAgent,
  approveAgent,
  cancelAgent,
  executeAgentPlan,
  getAgentPlan,
  IpcError,
  startAgent,
  steerAgent,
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

function isSteerStatusEvent(kind: AgentEventDto['kind']): boolean {
  return kind === 'steerQueued' || kind === 'steerInjected' || kind === 'steerDiscarded';
}

/** 会话运行时：挂在 App 层，切菜单不丢消息、不取消循环 */
export function useAgentChat() {
  const { message } = App.useApp();
  const { settings } = useProvidersSettings();
  const sessionIdRef = useRef(createChatId());
  // 同步挡住 loading 生效前的重复提交；running 只驱动界面
  const runningRef = useRef(false);
  const errorNotifiedRef = useRef(false);
  // 后端轮次：空闲发送时加一；插话开新一轮后改用 turnStarted 给出的轮次
  const turnRef = useRef(0);
  // Channel 可能晚于命令落定；用运行序号丢掉上一跑的迟到事件
  const runRef = useRef(0);
  // 当前轮 start / 开新一轮的 steer 尚未返回时大于 0；返回后即使界面仍在等 turnFinished 也不再当插话
  const commandInFlightRef = useRef(0);
  // 插话命令尚未返回：上一轮结束事件只收尾消息，等命令结果再决定是否清运行态
  const steerInFlightRef = useRef(0);
  const pendingTurnFinishRef = useRef(false);
  // 用户已点取消、但新一轮 turnStarted 尚未到达时，记下当时的轮次，事件到了再停新一轮
  const cancelRequestedTurnRef = useRef<number | null>(null);
  // 最近一次已收到 turnStarted 的轮次；空闲 start 不会发这个事件
  const turnStartedIdRef = useRef(0);
  // 连续插话按发送顺序入队，避免并发 steer 抢锁后顺序颠倒
  const steerChainRef = useRef(Promise.resolve());
  // 命令已落定但 Channel 未结束时又开了新一轮：旧轮事件只写回这则助手消息
  const drainingRunRef = useRef(0);
  const drainingAssistantIdRef = useRef<string | undefined>(undefined);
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
    drainingRunRef.current = 0;
    drainingAssistantIdRef.current = undefined;
    pendingTurnFinishRef.current = false;
    cancelRequestedTurnRef.current = null;
    runningRef.current = false;
    clearQuestion();
    setRunning(false);
    setRunningMode(undefined);
  };

  const closeAssistantById = (assistantId: string) => {
    const now = Date.now();
    setMessages((current) =>
      current.map((item) =>
        item.role === 'assistant' && item.id === assistantId && item.streaming
          ? closeStreamingAssistant(item, now)
          : item,
      ),
    );
  };

  /** 命令已落定又开新一轮时，把仍在等结束事件的上一轮标成收尾 */
  const beginDrainPreviousRun = () => {
    if (drainingAssistantIdRef.current) {
      closeAssistantById(drainingAssistantIdRef.current);
    }
    const { index } = assistantTarget(messagesRef.current);
    drainingRunRef.current = runRef.current;
    drainingAssistantIdRef.current =
      index >= 0 ? (messagesRef.current[index] as AssistantChatMessage).id : undefined;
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

  /** 启动失败时 Channel 事件可能赶不上再次发送，先把仍排队的插话标成未生效 */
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

  /** 收尾轮事件只改上一则助手消息，结束时不清新一轮运行态 */
  const handleDrainingEvent = (event: AgentEventDto) => {
    if (event.kind === 'steerDiscarded') {
      applySteerDiscarded(event.steerIds);
      return;
    }
    if (event.kind === 'steerQueued') {
      applySteerQueued(event);
      return;
    }
    if (event.kind === 'turnFinished') {
      const assistantId = drainingAssistantIdRef.current;
      if (assistantId) closeAssistantById(assistantId);
      drainingRunRef.current = 0;
      drainingAssistantIdRef.current = undefined;
      return;
    }
    const assistantId = drainingAssistantIdRef.current;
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
    if (event.kind === 'steerInjected') {
      applySteerInjected(event.steerIds, false);
      return;
    }
    if (event.kind === 'error') {
      errorNotifiedRef.current = true;
      message.error(event.message);
      return;
    }
    if (!assistantId) return;
    if (event.kind === 'textDelta') {
      appendAssistantDelta('text', event.text, assistantId);
      return;
    }
    if (event.kind === 'reasoningDelta') {
      appendAssistantDelta('reasoning', event.text, assistantId);
      return;
    }
    if (event.kind === 'toolStarted') {
      startTool(event.callId, event.name, event.arguments, event.workspaceRoot, assistantId);
      return;
    }
    if (event.kind === 'limitReached') {
      updateAssistant((assistant) => ({ ...assistant, limitReached: true }), assistantId);
    }
  };

  const handleEvent = (event: AgentEventDto, run: number) => {
    if (event.sessionId !== sessionIdRef.current) return;
    if (event.agentId !== MAIN_AGENT_ID) return;
    if (event.kind === 'planUpdated') {
      if (event.plan.status === 'completed' || event.plan.status === 'discarded') {
        setPlans((current) => current.filter((plan) => plan.id !== event.plan.id));
        return;
      }
      if (run !== 0 && run === drainingRunRef.current) return;
      if (run !== runRef.current || !runningRef.current) return;
      setPlans((current) => [
        ...current.filter((plan) => plan.workspaceId !== event.plan.workspaceId),
        event.plan,
      ]);
      return;
    }
    // 插话状态按 id 回写：命令落定、运行结束或新一轮已开始后，Channel 仍可能晚到
    if (event.kind === 'steerDiscarded') {
      applySteerDiscarded(event.steerIds);
      return;
    }
    if (event.kind === 'steerInjected') {
      applySteerInjected(event.steerIds, run === runRef.current && runningRef.current);
      return;
    }
    if (event.kind === 'steerQueued') {
      applySteerQueued(event);
      return;
    }
    if (run !== 0 && run === drainingRunRef.current) {
      handleDrainingEvent(event);
      return;
    }
    if (run !== runRef.current) return;
    if (event.kind === 'turnStarted') {
      turnRef.current = event.turnId;
      turnStartedIdRef.current = event.turnId;
      const requested = cancelRequestedTurnRef.current;
      if (requested !== null && requested !== event.turnId) {
        void cancelAgent(event.sessionId, event.turnId);
      }
      // 取消意图只覆盖当时那一轮及其紧接着开出的新轮，不能带到更后面的发送
      cancelRequestedTurnRef.current = null;
      return;
    }
    if (!runningRef.current) return;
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
      // 插话可能开新一轮；命令返回前先收尾助手消息，避免输入区提前变空闲
      if (steerInFlightRef.current > 0) {
        const now = Date.now();
        setMessages((current) =>
          current.map((item) =>
            item.role === 'assistant' && item.streaming ? closeStreamingAssistant(item, now) : item,
          ),
        );
        pendingTurnFinishRef.current = true;
        return;
      }
      finishAssistant();
      return;
    }
    if (event.kind === 'error') {
      errorNotifiedRef.current = true;
      message.error(event.message);
    }
  };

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

  /** 执行中插话；返回是否已把输入加入消息 */
  const steer = async (input: string): Promise<boolean> => {
    const request = modelRequest();
    const workspace = workspaceRef.current;
    const requestMode = modeRef.current;
    if (!request || !workspace) return false;
    const steerId = createChatId();
    const wasRunning = runningRef.current;
    const endsQuestion = Boolean(pendingQuestionRef.current);
    const waitingApproval = messagesRef.current.some(
      (item) =>
        item.role === 'assistant' &&
        item.parts.some((part) => part.kind === 'tool' && part.approvalStatus === 'pending'),
    );
    setMessages((current) => [
      ...current,
      wasRunning
        ? {
            id: steerId,
            role: 'system',
            steerId,
            content: input,
            status: 'queued',
            waitingApproval,
            endsQuestion,
            streaming: false,
          }
        : { id: steerId, role: 'user', content: input, streaming: false },
    ]);

    if (!wasRunning) {
      turnRef.current += 1;
      runRef.current += 1;
      runningRef.current = true;
      errorNotifiedRef.current = false;
      setRunning(true);
      setRunningMode(requestMode);
      setMessages((current) => [...current, newAssistant(Date.now())]);
    }

    let converted = false;
    let run = runRef.current;
    // 命令已拒绝：后端若已尝试开新一轮，登记后失败不会再发 turnFinished
    let commandFailed = false;
    // 本条插话的 Channel 出现过开新一轮的事件（含 turnStarted）
    let sawNewRoundEvent = false;
    const convertToUserMessage = () => {
      if (converted || !wasRunning) return;
      converted = true;
      pendingTurnFinishRef.current = false;
      // 发送时仍在运行，但到达后端时本轮已结束：改为普通用户消息并接上新的回复
      beginDrainPreviousRun();
      run = ++runRef.current;
      runningRef.current = true;
      setRunning(true);
      setRunningMode(requestMode);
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
    };
    /** 开新一轮已失败且不会再有结束事件时，把界面收回空闲 */
    const settleFailedNewRound = () => {
      if (wasRunning && !converted) {
        convertToUserMessage();
      }
      discardQueuedSteers();
      if (runningRef.current) {
        finishAssistant();
      }
    };

    let releaseChain = () => undefined as void;
    const previous = steerChainRef.current;
    steerChainRef.current = new Promise<void>((resolve) => {
      releaseChain = resolve;
    });
    let released = false;
    const releaseOnce = () => {
      if (released) return;
      released = true;
      releaseChain();
    };
    commandInFlightRef.current += 1;
    steerInFlightRef.current += 1;
    try {
      await previous;
      const turn = turnRef.current;
      run = converted ? run : runRef.current;
      const outcome = await steerAgent(
        {
          sessionId: sessionIdRef.current,
          steerId,
          turnId: turn,
          expectRunning: wasRunning,
          input,
          ...request,
          workspaceId: workspace,
          mode: requestMode,
        },
        (event) => {
          if (event.kind === 'turnStarted') {
            turnRef.current = event.turnId;
          }
          // 新一轮的输出经插话的 Channel 推送，可能早于命令返回；先改成普通用户消息，输出才会落在它下方
          if (wasRunning && !isSteerStatusEvent(event.kind)) {
            sawNewRoundEvent = true;
            convertToUserMessage();
          }
          // 新一轮已登记即可放行后续插话，不必等这一轮跑完
          if (event.kind === 'turnStarted') {
            releaseOnce();
          }
          handleEvent(event, run);
          // 命令已拒绝后才到的开新一轮事件：登记后失败不会再发 turnFinished，必须在这里收尾
          if (
            commandFailed &&
            wasRunning &&
            !isSteerStatusEvent(event.kind) &&
            run === runRef.current
          ) {
            settleFailedNewRound();
          }
        },
      );
      if (outcome === 'started') {
        convertToUserMessage();
      }
    } catch (error) {
      commandFailed = true;
      if (run !== runRef.current) return true;
      if (!errorNotifiedRef.current) {
        message.error(toErrorMessage(error));
      }
      // 后端带错误码的拒绝说明请求已处理：原轮仍在跑时插话会入队成功，不会走到这里
      const backendRejected = error instanceof IpcError && error.code !== null;
      // 原轮仍在输出：不能提前收尾，否则后续增量会被丢掉
      const originalStillRunning =
        wasRunning &&
        runningRef.current &&
        !pendingTurnFinishRef.current &&
        !converted &&
        !sawNewRoundEvent &&
        !backendRejected;
      if (originalStillRunning) {
        setMessages((current) =>
          current.map((item) =>
            item.role === 'system' && item.steerId === steerId
              ? { ...item, status: 'discarded' }
              : item,
          ),
        );
      } else {
        // 开新一轮失败时后端可能已记下提问，界面保留为用户消息，与普通发送失败一致
        settleFailedNewRound();
      }
    } finally {
      steerInFlightRef.current -= 1;
      commandInFlightRef.current -= 1;
      if (steerInFlightRef.current === 0 && pendingTurnFinishRef.current) {
        finishAssistant();
      }
      releaseOnce();
    }
    return true;
  };

  /** 发送用户消息或执行中插话；返回是否已收下输入，未收下时输入区保留草稿 */
  const send = async (raw: string): Promise<boolean> => {
    const input = raw.trim();
    if (!input) return false;
    const requestMode = modeRef.current;
    if (runningRef.current && commandInFlightRef.current > 0) {
      return steer(input);
    }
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

    // 命令已返回但结束事件未到：上一轮改走收尾，本条按新一轮启动
    if (runningRef.current) {
      beginDrainPreviousRun();
    }
    runningRef.current = true;
    errorNotifiedRef.current = false;
    const turn = ++turnRef.current;
    const run = ++runRef.current;
    setMessages((current) => [
      ...current,
      {
        id: createChatId(),
        role: 'user',
        content: input,
        streaming: false,
      },
      newAssistant(Date.now()),
    ]);
    setRunning(true);
    setRunningMode(requestMode);

    commandInFlightRef.current += 1;
    try {
      await startAgent(
        {
          sessionId: sessionIdRef.current,
          turnId: turn,
          input,
          ...request,
          workspaceId: workspace,
          mode: requestMode,
        },
        (event) => handleEvent(event, run),
      );
    } catch (error) {
      if (run !== runRef.current) return true;
      if (!errorNotifiedRef.current) {
        message.error(toErrorMessage(error));
      }
      discardQueuedSteers();
      if (runningRef.current) {
        finishAssistant();
      }
    } finally {
      commandInFlightRef.current -= 1;
    }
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
    if (!runningRef.current) return;
    const turn = turnRef.current;
    // 当前轮已经收到 turnStarted 时不必再等事件；否则记下，等新一轮登记后再停
    cancelRequestedTurnRef.current = turnStartedIdRef.current === turn ? null : turn;
    try {
      await cancelAgent(sessionIdRef.current, turn);
    } catch (error) {
      messageRef.current.error(toErrorMessage(error));
    }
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
    const turn = ++turnRef.current;
    const run = ++runRef.current;
    runningRef.current = true;
    errorNotifiedRef.current = false;
    setRunning(true);
    setRunningMode('execute');
    setExecutingPlanId(planId);
    setMessages((current) => [...current, newAssistant(Date.now())]);
    commandInFlightRef.current += 1;
    try {
      await executeAgentPlan(
        {
          sessionId: sessionIdRef.current,
          planId,
          turnId: turn,
          ...request,
        },
        (event) => handleEvent(event, run),
      );
      return true;
    } catch (error) {
      if (run !== runRef.current) return true;
      if (!errorNotifiedRef.current) {
        message.error(toErrorMessage(error));
      }
      discardQueuedSteers();
      if (runningRef.current) finishAssistant();
      return false;
    } finally {
      commandInFlightRef.current -= 1;
      setExecutingPlanId((current) => (current === planId ? undefined : current));
    }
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
