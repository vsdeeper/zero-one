import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createWrapper } from '@tests/render';
import { setProvidersSettings } from '@/components/model-providers/store';
import type { AgentEventDto } from '@/lib/api';

const {
  startAgent,
  subscribeAgent,
  cancelAgent,
  steerAgent,
  executeAgentPlan,
  getAgentPlan,
  approveAgent,
  answerAgent,
  openAgentWorkspace,
  getAgentSession,
  listAgentItems,
  getAgentUsage,
  updateAgentSession,
} = vi.hoisted(() => ({
  startAgent: vi.fn(),
  subscribeAgent: vi.fn(),
  cancelAgent: vi.fn(async () => undefined),
  steerAgent: vi.fn(),
  executeAgentPlan: vi.fn(),
  getAgentPlan: vi.fn(),
  approveAgent: vi.fn(async () => undefined),
  answerAgent: vi.fn(async () => undefined),
  openAgentWorkspace: vi.fn(),
  getAgentSession: vi.fn(),
  listAgentItems: vi.fn(),
  getAgentUsage: vi.fn(),
  updateAgentSession: vi.fn(),
}));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return {
    ...actual,
    startAgent,
    subscribeAgent,
    cancelAgent,
    steerAgent,
    executeAgentPlan,
    getAgentPlan,
    approveAgent,
    answerAgent,
    openAgentWorkspace,
    getAgentSession,
    listAgentItems,
    getAgentUsage,
    updateAgentSession,
  };
});

import { useAgentChat } from './use-agent-chat';

let emitTest: ((event: AgentEventDto) => void) | undefined;
const emit = (event: AgentEventDto) => emitTest?.(event);

/** 测试事件大多写成 seq: 1；按到达顺序改成递增序号，避免后到的事件被当成重复丢掉 */
function sequenced(onEvent: (event: AgentEventDto) => void) {
  let seq = 0;
  return (event: AgentEventDto) => {
    seq += 1;
    onEvent(event.seq > 1 ? event : { ...event, seq });
  };
}

const flashModel = {
  id: 'deepseek-flash',
  displayName: 'Flash',
  contextWindow: 128000,
  maxOutputTokens: 8192,
  inputTypes: ['text'] as ['text'],
  reasoningEnabled: true,
  reasoningLevels: [
    { tier: 'low' as const, apiValue: 'low' },
    { tier: 'high' as const, apiValue: 'high' },
    { tier: 'off' as const, apiValue: 'off' },
  ],
};

async function renderChat() {
  const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
  await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
  return rendered;
}

describe('useAgentChat M4 交互', () => {
  beforeEach(async () => {
    startAgent.mockReset();
    subscribeAgent.mockReset();
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
    });
    startAgent.mockResolvedValue({ turnId: 1 });
    cancelAgent.mockReset();
    steerAgent.mockReset();
    approveAgent.mockReset();
    answerAgent.mockReset();
    approveAgent.mockResolvedValue(undefined);
    answerAgent.mockResolvedValue(undefined);
    steerAgent.mockResolvedValue({ outcome: 'queued', turnId: 1 });
    openAgentWorkspace.mockImplementation(async (workspaceId?: string) => ({
      id: workspaceId === 'other' ? 's-other' : 's1',
      workspaceId: workspaceId || 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    getAgentSession.mockImplementation(async (workspaceId: string) =>
      openAgentWorkspace(workspaceId),
    );
    listAgentItems.mockResolvedValue({
      items: [],
      hasMore: false,
      historySeq: 0,
      activeTurn: null,
      queuedSteers: [],
    });
    getAgentUsage.mockResolvedValue({
      inputTokens: null,
      contextWindow: 128000,
      occupancy: null,
      totals: {
        inputTokens: 0,
        outputTokens: 0,
        cacheHitTokens: null,
        cacheMissTokens: null,
      },
    });
    updateAgentSession.mockResolvedValue({});
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [flashModel] }] });
  });

  it('审批事件挂到工具卡片，批准后发送决定并接收实时输出', async () => {
    let finishTurn: (() => void) | undefined;
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emit({
        seq: 1,
        ...base,
        kind: 'toolStarted',
        callId: 'c1',
        name: 'run_shell',
        arguments: JSON.stringify({ command: 'echo hi' }),
        workspaceRoot: 'C:\\work',
      });
      emit({
        seq: 1,
        ...base,
        kind: 'approvalRequired',
        callId: 'c1',
        approval: {
          kind: 'shell',
          command: 'echo hi',
          timeoutSeconds: 120,
          scripts: [],
          risks: [],
        },
      });
      finishTurn = () => {
        emit({
          seq: 1,
          ...base,
          kind: 'toolOutputDelta',
          callId: 'c1',
          delta: 'hi\n',
        });
        emit({
          seq: 1,
          ...base,
          kind: 'toolFinished',
          callId: 'c1',
          output: 'hi\n',
          isError: false,
          meta: { kind: 'shell', exitCode: 0, timedOut: false, cancelled: false },
        });
        emit({
          seq: 1,
          ...base,
          kind: 'turnFinished',
          cancelled: false,
        });
      };
      return { turnId: 1 };
    });
    const { result } = await renderChat();
    let pending: Promise<boolean> | undefined;
    act(() => {
      pending = result.current.send('跑命令');
    });
    await waitFor(() => {
      const assistant = result.current.messages.find((item) => item.role === 'assistant');
      expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
        name: 'run_shell',
        approvalStatus: 'pending',
      });
    });
    await act(async () => {
      await result.current.approve('c1', 'allow');
    });
    expect(approveAgent).toHaveBeenCalledWith(expect.any(String), 'c1', 'allow');
    await act(async () => {
      finishTurn?.();
      await pending;
    });
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
      approvalStatus: 'allowed',
      output: 'hi\n',
      toolStatus: 'success',
      meta: { kind: 'shell', exitCode: 0 },
    });
  });

  it('提问卡提交逐题答案后关闭并记录', async () => {
    let finishTurn: (() => void) | undefined;
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emit({
        seq: 1,
        ...base,
        kind: 'toolStarted',
        callId: 'q1',
        name: 'ask_question',
        arguments: '{}',
        workspaceRoot: 'C:\\work',
      });
      emit({
        seq: 1,
        ...base,
        kind: 'questionRequired',
        callId: 'q1',
        questions: [
          {
            question: '选哪个',
            options: [
              { label: 'A', recommended: false },
              { label: 'B', recommended: true },
            ],
            multiSelect: false,
          },
        ],
      });
      finishTurn = () => {
        emit({
          seq: 1,
          ...base,
          kind: 'toolFinished',
          callId: 'q1',
          output: '问题 1：选哪个',
          isError: false,
          meta: { kind: 'question', answered: true, endedByMessage: false },
        });
        emit({
          seq: 1,
          ...base,
          kind: 'turnFinished',
          cancelled: false,
        });
      };
      return { turnId: 1 };
    });
    const { result } = await renderChat();
    let pending: Promise<boolean> | undefined;
    act(() => {
      pending = result.current.send('提问');
    });
    await waitFor(() => {
      expect(result.current.pendingQuestion?.callId).toBe('q1');
    });
    act(() => {
      result.current.updateQuestionDraft(0, { selected: [1] });
    });
    await act(async () => {
      await result.current.submitQuestionAnswers();
    });
    expect(answerAgent).toHaveBeenCalledWith(expect.any(String), 'q1', [
      { questionIndex: 0, selected: [1], other: null, skipped: false },
    ]);
    expect(result.current.pendingQuestion).toBeUndefined();
    await act(async () => {
      finishTurn?.();
      await pending;
    });
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
      questionAnswers: [{ questionIndex: 0, selected: [1], other: null, skipped: false }],
      questionEndedByMessage: false,
    });
  });

  it('等待提问时发送消息走插话并关闭提问卡', async () => {
    let finishTurn: (() => void) | undefined;
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emit({
        seq: 1,
        ...base,
        kind: 'toolStarted',
        callId: 'q1',
        name: 'ask_question',
        arguments: '{}',
        workspaceRoot: 'C:\\work',
      });
      emit({
        seq: 1,
        ...base,
        kind: 'questionRequired',
        callId: 'q1',
        questions: [
          {
            question: '选哪个',
            options: [
              { label: 'A', recommended: false },
              { label: 'B', recommended: false },
            ],
            multiSelect: false,
          },
        ],
      });
      finishTurn = () => {
        emit({
          seq: 1,
          ...base,
          kind: 'toolFinished',
          callId: 'q1',
          output: '用户没有在提问卡上作答',
          isError: false,
          meta: { kind: 'question', answered: false, endedByMessage: true },
        });
        emit({
          seq: 1,
          ...base,
          kind: 'turnFinished',
          cancelled: false,
        });
      };
      return { turnId: 1 };
    });
    steerAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      const event: AgentEventDto = {
        ...base,
        seq: 1,
        kind: 'steerQueued',
        steerId: request.steerId,
        text: request.input,
        waitingApproval: false,
        endsQuestion: true,
      };
      emit(event);
      return { outcome: 'queued', turnId: 1 };
    });
    const { result } = await renderChat();
    let pending: Promise<boolean> | undefined;
    act(() => {
      pending = result.current.send('先提问');
    });
    await waitFor(() => {
      expect(result.current.pendingQuestion?.callId).toBe('q1');
    });
    await act(async () => {
      await result.current.send('我直接回复');
    });
    expect(result.current.pendingQuestion).toBeUndefined();
    const steerMessage = result.current.messages.find(
      (item) => item.role === 'system' && item.steerId.length > 0,
    );
    expect(steerMessage).toMatchObject({ endsQuestion: true, content: '我直接回复' });
    await act(async () => {
      finishTurn?.();
      await pending;
    });
  });

  it('批准返回前工具已经结束时，保留成功结果且不改回执行中', async () => {
    let session = '';
    let finishTurn: (() => void) | undefined;
    let releaseApprove: (() => void) | undefined;
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      finishTurn = () => undefined;
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emit({
        seq: 1,
        ...base,
        kind: 'toolStarted',
        callId: 'c-list',
        name: 'list_dir',
        arguments: JSON.stringify({ path: 'C:\\Users\\Administrator\\m4-outside' }),
        workspaceRoot: 'C:\\work',
      });
      emit({
        seq: 1,
        ...base,
        kind: 'approvalRequired',
        callId: 'c-list',
        approval: {
          kind: 'outsideRead',
          path: 'C:\\Users\\Administrator\\m4-outside',
          scope: 'directory',
          validity: '本次运行期间有效',
          risks: [],
        },
      });
      return Promise.resolve({ turnId: 1 });
    });
    approveAgent.mockImplementation(
      () =>
        new Promise<undefined>((resolve) => {
          releaseApprove = () => {
            resolve(undefined);
          };
        }),
    );
    const { result } = await renderChat();
    let pending: Promise<boolean> | undefined;
    act(() => {
      pending = result.current.send('列出区外目录');
    });
    await waitFor(() => {
      const assistant = result.current.messages.find((item) => item.role === 'assistant');
      expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
        name: 'list_dir',
        approvalStatus: 'pending',
      });
    });

    let approving: Promise<void> | undefined;
    act(() => {
      approving = result.current.approve('c-list', 'allow');
    });
    await waitFor(() => {
      expect(approveAgent).toHaveBeenCalled();
    });
    act(() => {
      emit({
        seq: 1,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        kind: 'toolFinished',
        callId: 'c-list',
        output: 'C:/Users/Administrator/m4-outside/.env',
        isError: false,
        meta: null,
      });
    });
    await act(async () => {
      releaseApprove?.();
      await approving;
    });
    act(() => {
      emit({
        seq: 1,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        kind: 'turnFinished',
        cancelled: false,
      });
    });
    await act(async () => {
      finishTurn?.();
      await pending;
    });

    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
      approvalStatus: 'allowed',
      toolStatus: 'success',
      output: 'C:/Users/Administrator/m4-outside/.env',
    });
  });

  it('等待审批时连发两条，允许并注入后继续在插话下方输出', async () => {
    let session = '';
    let finishTurn: (() => void) | undefined;
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      finishTurn = () => undefined;
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emit({
        seq: 1,
        ...base,
        kind: 'toolStarted',
        callId: 'c1',
        name: 'run_shell',
        arguments: JSON.stringify({ command: 'Get-Location' }),
        workspaceRoot: 'C:\\work',
      });
      emit({
        seq: 1,
        ...base,
        kind: 'approvalRequired',
        callId: 'c1',
        approval: {
          kind: 'shell',
          command: 'Get-Location',
          timeoutSeconds: 120,
          scripts: [],
          risks: [],
        },
      });
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (request) => {
      emit({
        seq: 1,
        kind: 'steerQueued',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        steerId: request.steerId,
        text: request.input,
        waitingApproval: true,
        endsQuestion: false,
      });
      return { outcome: 'queued', turnId: 1 };
    });
    const { result } = await renderChat();
    let pending: Promise<boolean> | undefined;
    act(() => {
      pending = result.current.send('看一下路径');
    });
    await waitFor(() => {
      const assistant = result.current.messages.find((item) => item.role === 'assistant');
      expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
        name: 'run_shell',
        approvalStatus: 'pending',
      });
    });
    await act(async () => {
      await result.current.send('先停一下，等我决定');
      await result.current.send('先停一下，等我决定');
    });
    const steers = result.current.messages.filter((item) => item.role === 'system');
    expect(steers).toHaveLength(2);
    expect(steers.every((item) => item.role === 'system' && item.status === 'queued')).toBe(true);
    const steerIds = steers.flatMap((item) => (item.role === 'system' ? [item.steerId] : []));

    await act(async () => {
      await result.current.approve('c1', 'allow');
    });
    const base = {
      sessionId: session,
      agentId: 'main',
      parentAgentId: null,
      turnId: 1,
    };
    act(() => {
      emit({
        seq: 1,
        ...base,
        kind: 'toolFinished',
        callId: 'c1',
        output: 'Path\nC:\\work',
        isError: false,
        meta: { kind: 'shell', exitCode: 0, timedOut: false, cancelled: false },
      });
      emit({
        seq: 1,
        ...base,
        kind: 'steerInjected',
        steerIds: steerIds.slice(0, 1),
      });
    });
    // 仍在排队的插话留在等待气泡下方
    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'system',
      'assistant',
      'system',
    ]);
    expect(result.current.messages[3]).toMatchObject({ streaming: true, parts: [] });
    act(() => {
      emit({
        seq: 1,
        ...base,
        kind: 'steerInjected',
        steerIds: steerIds.slice(1),
      });
    });
    // 连续注入只保留最后一条插话下方的等待气泡
    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'system',
      'system',
      'assistant',
    ]);
    const waiting = result.current.messages[4];
    expect(waiting).toMatchObject({ streaming: true, parts: [] });
    act(() => {
      emit({
        seq: 1,
        ...base,
        kind: 'textDelta',
        text: '已停下，等你决定。',
      });
      emit({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
    });
    await act(async () => {
      finishTurn?.();
      await pending;
    });

    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'system',
      'system',
      'assistant',
    ]);
    expect(result.current.messages[2]).toMatchObject({ status: 'injected' });
    expect(result.current.messages[3]).toMatchObject({ status: 'injected' });
    const followUp = result.current.messages[4];
    expect(followUp?.role).toBe('assistant');
    expect(followUp?.id).toBe(waiting?.id);
    if (followUp?.role === 'assistant') {
      expect(followUp.parts.map((part) => part.text)).toEqual(['已停下，等你决定。']);
    }
    expect(result.current.running).toBe(false);
  });
});
