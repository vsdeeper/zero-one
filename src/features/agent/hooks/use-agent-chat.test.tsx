import { act, renderHook, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createWrapper } from '@tests/render';
import { setProvidersSettings } from '@/components/model-providers/store';
import { IpcError, type AgentEventDto } from '@/lib/api';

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

describe('useAgentChat', () => {
  beforeEach(async () => {
    startAgent.mockReset();
    subscribeAgent.mockReset();
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
    });
    let nextTurn = 0;
    cancelAgent.mockReset();
    steerAgent.mockReset();
    executeAgentPlan.mockReset();
    getAgentPlan.mockReset();
    approveAgent.mockReset();
    answerAgent.mockReset();
    startAgent.mockImplementation(async () => ({ turnId: ++nextTurn }));
    executeAgentPlan.mockImplementation(async () => ({ turnId: ++nextTurn }));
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

  async function renderChat() {
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    return rendered;
  }

  it('发送后把流式事件写进助手消息', async () => {
    startAgent.mockImplementation(async (_request) => {
      emitTest?.({
        seq: 1,
        kind: 'reasoningDelta',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '想',
      });
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '答',
      });
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      return { turnId: 1 };
    });

    const { result } = await renderChat();
    await act(async () => {
      await result.current.send('问一句');
    });

    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });
    expect(result.current.messages[0]).toMatchObject({ role: 'user', content: '问一句' });
    expect(result.current.messages[1]).toMatchObject({
      role: 'assistant',
      streaming: false,
      parts: [
        { kind: 'reasoning', text: '想' },
        { kind: 'text', text: '答' },
      ],
    });
    const finished = result.current.messages[1];
    expect(finished?.role).toBe('assistant');
    if (finished?.role === 'assistant') {
      expect(finished.startedAt).toEqual(expect.any(Number));
      expect(finished.endedAt).toEqual(expect.any(Number));
    }
    expect(result.current.sessionTitle).toBeUndefined();
    expect(startAgent).toHaveBeenCalledWith(
      expect.objectContaining({
        providerId: 'deepseek',
        model: 'deepseek-flash',
        reasoningEnabled: true,
        reasoningEffort: 'high',
        maxOutputTokens: 8192,
      }),
    );
  });

  it('交错到达的思考与正文保持独立分段', async () => {
    startAgent.mockImplementation(async (_request) => {
      const base = {
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'reasoningDelta',
        text: '先看',
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'reasoningDelta',
        text: '结构',
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'textDelta',
        text: '中间',
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'reasoningDelta',
        text: '再核对',
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'textDelta',
        text: '结论',
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
      return { turnId: 1 };
    });

    const { result } = await renderChat();
    await act(async () => {
      await result.current.send('问一句');
    });

    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });
    const assistant = result.current.messages[1];
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role !== 'assistant') return;
    expect(assistant.parts.map((part) => ({ kind: part.kind, text: part.text }))).toEqual([
      { kind: 'reasoning', text: '先看结构' },
      { kind: 'text', text: '中间' },
      { kind: 'reasoning', text: '再核对' },
      { kind: 'text', text: '结论' },
    ]);
  });

  it('默认推理档位为 high，改选后按所选档位发送', async () => {
    startAgent.mockResolvedValue({ turnId: 1 });
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.reasoningValue).toBe('high');
    });
    expect(result.current.reasoningOptions.map((item) => item.value)).toEqual([
      'low',
      'high',
      'off',
    ]);

    expect(result.current.cascaderValue).toEqual(['deepseek::deepseek-flash', 'high']);

    act(() => {
      result.current.setCascaderValue(['deepseek::deepseek-flash', 'low']);
    });
    expect(result.current.reasoningValue).toBe('low');

    await act(async () => {
      await result.current.send('问一句');
    });
    expect(startAgent).toHaveBeenCalledWith(
      expect.objectContaining({
        reasoningEnabled: true,
        reasoningEffort: 'low',
        maxOutputTokens: 8192,
      }),
    );
  });

  it('清空模型后不再回落到默认项', async () => {
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });
    act(() => {
      result.current.setSelectedModel(null);
    });
    expect(result.current.modelValue).toBeUndefined();
  });

  it('已选模型从配置中消失后回落默认项', async () => {
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });
    act(() => {
      result.current.setCascaderValue(['deepseek::deepseek-flash', 'high']);
    });

    await act(async () => {
      await setProvidersSettings({ items: [] });
    });
    expect(result.current.modelOptions).toEqual([]);
    expect(result.current.modelValue).toBeUndefined();
    expect(result.current.cascaderValue).toBeUndefined();
  });

  it('运行中取消会调用 cancelAgent', async () => {
    let finish: (() => void) | undefined;
    let sessionId = '';
    startAgent.mockImplementation((request) => {
      sessionId = request.sessionId;
      finish = () => undefined;
      return Promise.resolve({ turnId: 1 });
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('慢慢答');
    });
    await waitFor(() => {
      expect(result.current.running).toBe(true);
    });
    await act(async () => {
      await result.current.cancel();
    });
    expect(cancelAgent).toHaveBeenCalledWith(sessionId, 1);
    finish?.();
  });

  it('运行中再次发送作为插话，不重复启动顶层循环', async () => {
    startAgent.mockImplementation(() => Promise.resolve({ turnId: 1 }));
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      void result.current.send('一次');
      void result.current.send('二次');
    });

    expect(startAgent).toHaveBeenCalledTimes(1);
    expect(steerAgent).toHaveBeenCalledTimes(1);
    expect(steerAgent).toHaveBeenCalledWith(expect.objectContaining({ input: '二次', turnId: 1 }));
    expect(result.current.messages.filter((item) => item.role === 'user')).toHaveLength(1);
    expect(result.current.messages[0]).toMatchObject({ role: 'user', content: '一次' });
    expect(result.current.messages).toContainEqual(
      expect.objectContaining({ role: 'system', content: '二次', status: 'queued' }),
    );
  });

  it('流失败时错误事件与命令拒绝只提示一次', async () => {
    startAgent.mockImplementation(async (request) => {
      emitTest?.({
        seq: 1,
        kind: 'error',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        message: '模型挂了',
      });
      throw new Error('模型挂了');
    });
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('问一句');
    });

    expect(await screen.findByText('模型挂了')).toBeInTheDocument();
    expect(document.querySelectorAll('.ant-message-notice')).toHaveLength(1);
    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });
  });

  it('仅命令拒绝时仍提示错误', async () => {
    startAgent.mockRejectedValue(new Error('未配置密钥'));
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('问一句');
    });

    expect(await screen.findByText('未配置密钥')).toBeInTheDocument();
    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });
  });

  it('启动尚未返回时取消，启动失败后再发送不会误停新一轮', async () => {
    let rejectStart: ((error: Error) => void) | undefined;
    startAgent.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectStart = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.cancel();
    });
    expect(cancelAgent).not.toHaveBeenCalled();

    await act(async () => {
      rejectStart?.(new Error('未配置密钥'));
    });
    expect(await screen.findByText('未配置密钥')).toBeInTheDocument();
    await waitFor(() => expect(result.current.running).toBe(false));

    startAgent.mockImplementation(async () => ({ turnId: 1 }));
    await act(async () => {
      await result.current.send('再问');
    });
    expect(cancelAgent).not.toHaveBeenCalled();
    expect(result.current.running).toBe(true);
  });

  it('执行计划尚未返回时取消，执行失败后再发送不会误停新一轮', async () => {
    let rejectExecute: ((error: Error) => void) | undefined;
    executeAgentPlan.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectExecute = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.executePlan('p1');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.cancel();
    });
    expect(cancelAgent).not.toHaveBeenCalled();

    await act(async () => {
      rejectExecute?.(new Error('计划不可用'));
    });
    expect(await screen.findByText('计划不可用')).toBeInTheDocument();
    await waitFor(() => expect(result.current.running).toBe(false));

    startAgent.mockImplementation(async () => ({ turnId: 1 }));
    await act(async () => {
      await result.current.send('再问');
    });
    expect(cancelAgent).not.toHaveBeenCalled();
    expect(result.current.running).toBe(true);
  });

  it('插话开新一轮尚未返回时取消，插话失败后再发送不会误停新一轮', async () => {
    let sessionId = '';
    let rejectSteer: ((error: Error) => void) | undefined;
    startAgent.mockImplementation((request) => {
      sessionId = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectSteer = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    await act(async () => {
      await result.current.cancel();
    });
    expect(cancelAgent).not.toHaveBeenCalled();

    await act(async () => {
      rejectSteer?.(new Error('插话失败'));
    });
    expect(await screen.findByText('插话失败')).toBeInTheDocument();
    await waitFor(() => expect(result.current.running).toBe(false));

    startAgent.mockImplementation(async () => ({ turnId: 2 }));
    await act(async () => {
      await result.current.send('再问');
    });
    expect(cancelAgent).not.toHaveBeenCalled();
    expect(result.current.running).toBe(true);
  });

  it('首次订阅失败后再次发送会重新订阅', async () => {
    subscribeAgent.mockRejectedValueOnce(new Error('订阅失败'));
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
    });
    const { result } = await renderChat();
    await waitFor(() => expect(subscribeAgent).toHaveBeenCalled());

    startAgent.mockImplementation(async (request) => {
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '答',
      });
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      return { turnId: 1 };
    });
    await act(async () => {
      await result.current.send('问一句');
    });
    expect(subscribeAgent).toHaveBeenCalledTimes(2);
    await waitFor(() => expect(result.current.running).toBe(false));
    const assistant = result.current.messages[1];
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.map((part) => part.text)).toEqual(['答']);
    }
  });

  it('启动失败后把仍排队的插话标成未生效，再次发送也不会一直 queued', async () => {
    let rejectStart: ((error: Error) => void) | undefined;
    startAgent.mockImplementation(
      () =>
        new Promise<void>((_resolve, reject) => {
          rejectStart = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('补充');
    });
    await waitFor(() => {
      expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
        content: '补充',
        status: 'queued',
      });
    });

    await act(async () => {
      rejectStart?.(new Error('未配置密钥'));
    });
    expect(await screen.findByText('未配置密钥')).toBeInTheDocument();
    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '补充',
      status: 'discarded',
    });

    startAgent.mockImplementation(() => Promise.resolve({ turnId: 1 }));
    act(() => {
      void result.current.send('再问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '补充',
      status: 'discarded',
    });
  });

  it('启动失败后迟到的注入事件仍把插话标成已注入', async () => {
    let sessionId = '';
    let rejectStart: ((error: Error) => void) | undefined;
    startAgent.mockImplementation(
      (request) =>
        new Promise<void>((_resolve, reject) => {
          sessionId = request.sessionId;
          rejectStart = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('补充');
    });
    await waitFor(() => {
      expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
        content: '补充',
        status: 'queued',
      });
    });
    const steer = result.current.messages.find((item) => item.role === 'system');
    expect(steer).toMatchObject({ content: '补充', status: 'queued' });
    const steerId = steer?.role === 'system' ? steer.steerId : '';

    await act(async () => {
      rejectStart?.(new Error('模型挂了'));
    });
    expect(await screen.findByText('模型挂了')).toBeInTheDocument();
    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      status: 'discarded',
    });

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'steerInjected',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        steerIds: [steerId],
      });
    });
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '补充',
      status: 'injected',
    });
    // 本轮已结束，不再显示等待中的回复
    expect(result.current.messages.at(-1)?.role).toBe('system');
  });

  it('启动失败后再次发送，迟到的注入事件仍能改回已注入', async () => {
    let sessionId = '';
    let rejectStart: ((error: Error) => void) | undefined;
    startAgent.mockImplementation(
      (request) =>
        new Promise<void>((_resolve, reject) => {
          sessionId = request.sessionId;
          rejectStart = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('补充');
    });
    await waitFor(() => {
      expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
        content: '补充',
      });
    });
    const steer = result.current.messages.find((item) => item.role === 'system');
    const steerId = steer?.role === 'system' ? steer.steerId : '';

    await act(async () => {
      rejectStart?.(new Error('模型挂了'));
    });
    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });

    startAgent.mockImplementation(() => Promise.resolve({ turnId: 1 }));
    act(() => {
      void result.current.send('再问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      status: 'discarded',
    });

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'steerInjected',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        steerIds: [steerId],
      });
    });
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '补充',
      status: 'injected',
    });
    // 只有失败轮与新一轮各一则回复，迟到事件不新增
    expect(result.current.messages.filter((item) => item.role === 'assistant')).toHaveLength(2);
    const last = result.current.messages.at(-1);
    expect(last?.role).toBe('assistant');
    if (last?.role === 'assistant') {
      expect(last.streaming).toBe(true);
    }
  });

  it('命令先拒绝时迟到的错误与增量不重复提示、不改写本轮消息', async () => {
    let sessionId = '';
    startAgent.mockImplementation(async (request) => {
      sessionId = request.sessionId;
      throw new Error('模型挂了');
    });
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('问一句');
    });

    expect(await screen.findByText('模型挂了')).toBeInTheDocument();
    expect(document.querySelectorAll('.ant-message-notice')).toHaveLength(1);

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'error',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        message: '模型挂了',
      });
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '不该出现',
      });
    });

    expect(document.querySelectorAll('.ant-message-notice')).toHaveLength(1);
    const assistant = result.current.messages[1];
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role !== 'assistant') return;
    expect(assistant.streaming).toBe(false);
    expect(assistant.parts).toEqual([]);
  });

  it('上一轮迟到的增量不会写进下一轮助手消息', async () => {
    const handlers: Array<(event: AgentEventDto) => void> = [];
    let sessionId = '';
    startAgent.mockImplementation(async (request) => {
      handlers.push((event) => emitTest?.(event));
      sessionId = request.sessionId;
      if (handlers.length === 1) {
        emitTest?.({
          seq: 1,
          kind: 'textDelta',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          turnId: 1,
          text: '第一轮',
        });
        emitTest?.({
          seq: 1,
          kind: 'turnFinished',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          turnId: 1,
          cancelled: false,
        });
        return { turnId: 1 };
      }
      return { turnId: 2 };
    });

    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('第一问');
    });
    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });

    act(() => {
      void result.current.send('第二问');
    });
    await waitFor(() => {
      expect(result.current.running).toBe(true);
    });

    act(() => {
      handlers[0]?.({
        seq: 1,
        kind: 'textDelta',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '串台',
      });
    });

    expect(result.current.messages).toHaveLength(4);
    const secondAssistant = result.current.messages[3];
    expect(secondAssistant?.role).toBe('assistant');
    if (secondAssistant?.role !== 'assistant') return;
    expect(secondAssistant.parts).toEqual([]);
    const firstAssistant = result.current.messages[1];
    expect(firstAssistant?.role).toBe('assistant');
    if (firstAssistant?.role !== 'assistant') return;
    expect(firstAssistant.parts.map((part) => part.text)).toEqual(['第一轮']);
  });

  it('工具事件写入工具卡片，忽略其他 agent 的事件', async () => {
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    let session = '';
    const { result } = await renderChat();
    act(() => {
      void result.current.send('查代码');
    });
    await waitFor(() => {
      expect(emitTest).toBeDefined();
    });
    const base = () => ({ sessionId: session, agentId: 'main', parentAgentId: null, turnId: 1 });
    act(() => {
      emitTest?.({
        seq: 1,
        ...base(),
        agentId: 'sub',
        kind: 'toolStarted',
        callId: 'other',
        name: 'read_file',
        arguments: '{}',
        workspaceRoot: 'D:\\work\\zero-one',
      });
      emitTest?.({
        seq: 1,
        ...base(),
        kind: 'toolStarted',
        callId: 'c1',
        name: 'read_file',
        arguments: '{"path":"a.rs"}',
        workspaceRoot: 'D:\\work\\zero-one',
      });
      emitTest?.({
        seq: 1,
        ...base(),
        kind: 'toolFinished',
        callId: 'c1',
        output: '内容',
        isError: false,
        meta: null,
      });
      emitTest?.({
        seq: 1,
        ...base(),
        kind: 'limitReached',
      });
    });

    const assistant = result.current.messages[1];
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role !== 'assistant') return;
    expect(assistant.limitReached).toBe(true);
    expect(assistant.parts).toHaveLength(1);
    expect(assistant.parts[0]).toMatchObject({
      kind: 'tool',
      callId: 'c1',
      name: 'read_file',
      arguments: '{"path":"a.rs"}',
      workspaceRoot: 'D:\\work\\zero-one',
      output: '内容',
      toolStatus: 'success',
    });
  });

  it('插话注入前的输出留在插话上方，注入后的输出显示在插话下方', async () => {
    let session = '';
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    const base = () => ({ sessionId: session, agentId: 'main', parentAgentId: null, turnId: 1 });
    act(() => {
      emitTest?.({
        seq: 1,
        ...base(),
        kind: 'textDelta',
        text: '插话前',
      });
    });
    await act(async () => {
      await result.current.send('插话内容');
    });
    const steer = result.current.messages.find((item) => item.role === 'system');
    expect(steer).toMatchObject({ content: '插话内容', status: 'queued' });
    const steerId = steer?.role === 'system' ? steer.steerId : '';

    act(() => {
      emitTest?.({
        seq: 1,
        ...base(),
        kind: 'textDelta',
        text: '仍在输出',
      });
    });
    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'system',
    ]);

    act(() => {
      emitTest?.({
        seq: 1,
        ...base(),
        kind: 'steerInjected',
        steerIds: [steerId],
      });
      emitTest?.({
        seq: 1,
        ...base(),
        kind: 'textDelta',
        text: '插话后',
      });
    });
    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'system',
      'assistant',
    ]);
    expect(result.current.messages[2]).toMatchObject({ status: 'injected' });
    const before = result.current.messages[1];
    const after = result.current.messages[3];
    if (before?.role === 'assistant') {
      expect(before.parts.map((part) => part.text)).toEqual(['插话前仍在输出']);
      expect(before.streaming).toBe(false);
    }
    if (after?.role === 'assistant') {
      expect(after.parts.map((part) => part.text)).toEqual(['插话后']);
    }
  });

  it('取消后尚未注入的插话保留气泡并记为 discarded', async () => {
    let session = '';
    let finish: (() => void) | undefined;
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      finish = () => undefined;
      return Promise.resolve({ turnId: 1 });
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.send('未注入');
    });
    const steer = result.current.messages.find((item) => item.role === 'system');
    const steerId = steer?.role === 'system' ? steer.steerId : '';
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'steerDiscarded',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        steerIds: [steerId],
      });
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: true,
      });
    });
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '未注入',
      status: 'discarded',
    });
    finish?.();
  });

  it('插话到达时本轮已结束，改为普通用户消息并接收新一轮输出', async () => {
    startAgent.mockImplementation(() => Promise.resolve({ turnId: 1 }));
    steerAgent.mockImplementation(async (request) => {
      emitTest?.({
        seq: 1,
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新一轮',
      });
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        cancelled: false,
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.send('结束后的消息');
    });

    expect(result.current.messages.some((item) => item.role === 'system')).toBe(false);
    expect(result.current.messages).toContainEqual(
      expect.objectContaining({ role: 'user', content: '结束后的消息' }),
    );
    const last = result.current.messages.at(-1);
    expect(last?.role).toBe('assistant');
    if (last?.role === 'assistant') {
      expect(last.parts.map((part) => part.text)).toEqual(['新一轮']);
    }
    expect(result.current.running).toBe(false);
  });

  it('插话开新一轮后忽略上一轮迟到的结束事件', async () => {
    let startEmit: ((event: AgentEventDto) => void) | undefined;
    let steerEmit: ((event: AgentEventDto) => void) | undefined;
    let session = '';
    startAgent.mockImplementation((request) => {
      startEmit = emitTest;
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (request) => {
      steerEmit = emitTest;
      emitTest?.({
        seq: 1,
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新一轮',
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.send('结束后的消息');
    });

    act(() => {
      startEmit?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    expect(result.current.running).toBe(true);

    act(() => {
      steerEmit?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '继续写',
      });
    });
    const last = result.current.messages.at(-1);
    expect(last?.role).toBe('assistant');
    if (last?.role === 'assistant') {
      expect(last.parts.map((part) => part.text)).toEqual(['新一轮继续写']);
      expect(last.streaming).toBe(true);
    }

    act(() => {
      steerEmit?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        cancelled: false,
      });
    });
    expect(result.current.running).toBe(false);
  });

  it('start 先返回时下一条按新一轮发送，旧轮结束事件不能掐掉新回复', async () => {
    const handlers: Array<(event: AgentEventDto) => void> = [];
    let sessionId = '';
    startAgent.mockImplementation(async (request) => {
      handlers.push((event) => emitTest?.(event));
      sessionId = request.sessionId;
      if (handlers.length === 1) return { turnId: 1 };
      return { turnId: 2 };
    });

    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('第一问');
    });
    expect(result.current.running).toBe(true);
    act(() => {
      handlers[0]?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });

    await act(async () => {
      void result.current.send('第二问');
    });
    await waitFor(() => {
      expect(startAgent).toHaveBeenCalledTimes(2);
    });
    expect(steerAgent).not.toHaveBeenCalled();
    expect(startAgent).toHaveBeenLastCalledWith(expect.objectContaining({ input: '第二问' }));
    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'user',
      'assistant',
    ]);

    act(() => {
      handlers[0]?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    expect(result.current.running).toBe(true);

    act(() => {
      handlers[1]?.({
        seq: 1,
        kind: 'textDelta',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新回复',
      });
    });
    const secondAssistant = result.current.messages[3];
    expect(secondAssistant?.role).toBe('assistant');
    if (secondAssistant?.role === 'assistant') {
      expect(secondAssistant.parts.map((part) => part.text)).toEqual(['新回复']);
      expect(secondAssistant.streaming).toBe(true);
    }

    act(() => {
      handlers[1]?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        cancelled: false,
      });
    });
    expect(result.current.running).toBe(false);
  });

  it('命令落定后旧轮迟到的正文仍写进上一则助手消息', async () => {
    const handlers: Array<(event: AgentEventDto) => void> = [];
    let sessionId = '';
    startAgent.mockImplementation(async (request) => {
      handlers.push((event) => emitTest?.(event));
      sessionId = request.sessionId;
      if (handlers.length === 1) return { turnId: 1 };
      return { turnId: 2 };
    });

    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('第一问');
    });
    act(() => {
      handlers[0]?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    await act(async () => {
      void result.current.send('第二问');
    });
    await waitFor(() => {
      expect(startAgent).toHaveBeenCalledTimes(2);
    });

    act(() => {
      handlers[0]?.({
        seq: 1,
        kind: 'textDelta',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '旧回复',
      });
      handlers[0]?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      handlers[1]?.({
        seq: 1,
        kind: 'textDelta',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新回复',
      });
    });

    const firstAssistant = result.current.messages[1];
    expect(firstAssistant?.role).toBe('assistant');
    if (firstAssistant?.role === 'assistant') {
      expect(firstAssistant.parts.map((part) => part.text)).toEqual([]);
      expect(firstAssistant.streaming).toBe(false);
    }
    const secondAssistant = result.current.messages[3];
    expect(secondAssistant?.role).toBe('assistant');
    if (secondAssistant?.role === 'assistant') {
      expect(secondAssistant.parts.map((part) => part.text)).toEqual(['新回复']);
    }
    expect(result.current.running).toBe(true);
  });

  it('插话开新一轮时命令先返回，仍接收随后到达的输出', async () => {
    let steerEmit: ((event: AgentEventDto) => void) | undefined;
    let session = '';
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (_request) => {
      steerEmit = emitTest;
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.send('结束后的消息');
    });

    expect(result.current.running).toBe(true);
    expect(result.current.messages).toContainEqual(
      expect.objectContaining({ role: 'user', content: '结束后的消息' }),
    );

    act(() => {
      steerEmit?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '晚到的回复',
      });
      steerEmit?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        cancelled: false,
      });
    });
    const last = result.current.messages.at(-1);
    expect(last?.role).toBe('assistant');
    if (last?.role === 'assistant') {
      expect(last.parts.map((part) => part.text)).toEqual(['晚到的回复']);
    }
    expect(result.current.running).toBe(false);
  });

  it('插话命令返回前上一轮结束事件不清运行态', async () => {
    let startEmit: ((event: AgentEventDto) => void) | undefined;
    let steerEmit: ((event: AgentEventDto) => void) | undefined;
    let session = '';
    let releaseSteer: ((outcome: 'started') => void) | undefined;
    startAgent.mockImplementation((request) => {
      startEmit = emitTest;
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(
      (_request) =>
        new Promise<{ outcome: 'started'; turnId: number }>((resolve) => {
          steerEmit = emitTest;
          releaseSteer = () => resolve({ outcome: 'started', turnId: 2 });
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));

    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));

    act(() => {
      startEmit?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    expect(result.current.running).toBe(true);

    await act(async () => {
      releaseSteer?.('started');
    });
    expect(result.current.running).toBe(true);
    expect(result.current.messages).toContainEqual(
      expect.objectContaining({ role: 'user', content: '结束后的消息' }),
    );

    act(() => {
      steerEmit?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新一轮回复',
      });
    });
    const last = result.current.messages.at(-1);
    expect(last?.role).toBe('assistant');
    if (last?.role === 'assistant') {
      expect(last.parts.map((part) => part.text)).toEqual(['新一轮回复']);
    }
  });

  it('连续插话按发送顺序调用 steerAgent', async () => {
    const inputs: string[] = [];
    let releaseFirst: (() => void) | undefined;
    startAgent.mockImplementation(() => Promise.resolve({ turnId: 1 }));
    steerAgent.mockImplementation(async (request) => {
      inputs.push(request.input);
      if (inputs.length === 1) {
        await new Promise<void>((resolve) => {
          releaseFirst = resolve;
        });
      }
      return { outcome: 'queued', turnId: 1 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));

    act(() => {
      void result.current.send('先补充');
      void result.current.send('再纠正');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));
    expect(inputs).toEqual(['先补充']);

    await act(async () => {
      releaseFirst?.();
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(2));
    expect(inputs).toEqual(['先补充', '再纠正']);
    expect(result.current.messages.filter((item) => item.role === 'system')).toEqual([
      expect.objectContaining({ content: '先补充', status: 'queued' }),
      expect.objectContaining({ content: '再纠正', status: 'queued' }),
    ]);
  });

  it('插话开新一轮后，后续插话不必等首条命令返回', async () => {
    const turns: number[] = [];
    let releaseFirst: (() => void) | undefined;
    startAgent.mockImplementation(() => Promise.resolve({ turnId: 1 }));
    steerAgent.mockImplementation(async (request) => {
      turns.push(request.turnId);
      if (turns.length === 1) {
        emitTest?.({
          seq: 1,
          kind: 'turnStarted',
          steerId: request.steerId,
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          turnId: 2,
        });
        releaseFirst = () => undefined;
        return { outcome: 'started', turnId: 2 };
      }
      return { outcome: 'queued', turnId: 1 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));

    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));
    expect(result.current.messages).toContainEqual(
      expect.objectContaining({ role: 'user', content: '结束后的消息' }),
    );

    act(() => {
      void result.current.send('新一轮里的补充');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(2));
    expect(turns).toEqual([1, 2]);
    expect(steerAgent).toHaveBeenLastCalledWith(
      expect.objectContaining({ input: '新一轮里的补充', turnId: 2 }),
    );

    await act(async () => {
      releaseFirst?.();
    });
  });

  it('插话开新一轮失败时保留用户气泡', async () => {
    let startEmit: ((event: AgentEventDto) => void) | undefined;
    let session = '';
    let rejectSteer: ((error: Error) => void) | undefined;
    startAgent.mockImplementation((request) => {
      startEmit = emitTest;
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectSteer = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));

    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));
    act(() => {
      startEmit?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    await act(async () => {
      rejectSteer?.(new Error('工作区不可用'));
    });

    expect(await screen.findByText('工作区不可用')).toBeInTheDocument();
    expect(result.current.messages.some((item) => item.role === 'system')).toBe(false);
    expect(result.current.messages).toContainEqual(
      expect.objectContaining({ role: 'user', content: '结束后的消息' }),
    );
    expect(result.current.running).toBe(false);
  });

  it('原轮尚未结束时插话失败标为未生效并保持运行', async () => {
    let session = '';
    let rejectSteer: ((error: Error) => void) | undefined;
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectSteer = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));

    await act(async () => {
      rejectSteer?.(new Error('未配置密钥'));
    });
    expect(await screen.findByText('未配置密钥')).toBeInTheDocument();
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '结束后的消息',
      status: 'discarded',
    });
    expect(result.current.running).toBe(true);

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    expect(result.current.running).toBe(false);
  });

  it('插话失败且上一轮结束事件未到时保持运行', async () => {
    let session = '';
    let rejectSteer: ((error: Error) => void) | undefined;
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(
      () =>
        new Promise((_resolve, reject) => {
          rejectSteer = reject;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));

    await act(async () => {
      rejectSteer?.(new IpcError('工作区不可用', 'invalid_argument'));
    });

    expect(await screen.findByText('工作区不可用')).toBeInTheDocument();
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '结束后的消息',
      status: 'discarded',
    });
    expect(result.current.running).toBe(true);

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    expect(result.current.running).toBe(false);
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '结束后的消息',
      status: 'discarded',
    });
  });

  it('原轮仍在输出时插话失败不中断当前回复', async () => {
    let startEmit: ((event: AgentEventDto) => void) | undefined;
    let session = '';
    startAgent.mockImplementation((request) => {
      startEmit = emitTest;
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockRejectedValue(new Error('插话失败'));
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));

    await act(async () => {
      await result.current.send('补充');
    });

    expect(await screen.findByText('插话失败')).toBeInTheDocument();
    expect(result.current.running).toBe(true);
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '补充',
      status: 'discarded',
    });

    act(() => {
      startEmit?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '仍在答',
      });
    });
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.map((part) => part.text)).toEqual(['仍在答']);
      expect(assistant.streaming).toBe(true);
    }
  });

  it('插话开新一轮后取消使用新轮次', async () => {
    let sessionId = '';
    startAgent.mockImplementation((request) => {
      sessionId = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (request) => {
      emitTest?.({
        seq: 1,
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() =>
      expect(result.current.messages).toContainEqual(
        expect.objectContaining({ role: 'user', content: '结束后的消息' }),
      ),
    );

    await act(async () => {
      await result.current.cancel();
    });
    expect(cancelAgent).toHaveBeenCalledWith(sessionId, 2);
  });

  it('插话开新一轮后，turnStarted 到达前取消仍能停住新轮次', async () => {
    let sessionId = '';
    let steerEmit: ((event: AgentEventDto) => void) | undefined;
    startAgent.mockImplementation((request) => {
      sessionId = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (_request) => {
      steerEmit = emitTest;
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));

    await act(async () => {
      await result.current.cancel();
    });
    expect(cancelAgent).toHaveBeenCalledWith(sessionId, 2);

    act(() => {
      steerEmit?.({
        seq: 1,
        kind: 'turnStarted',
        steerId:
          result.current.messages.find((item) => item.role === 'system')?.role === 'system'
            ? result.current.messages.find((item) => item.role === 'system')!.steerId
            : null,
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
    });
    await waitFor(() => {
      expect(cancelAgent).toHaveBeenCalledWith(sessionId, 2);
    });
  });

  it('插话开新一轮后后续插话失败不中断当前回复', async () => {
    let steerEmit: ((event: AgentEventDto) => void) | undefined;
    let session = '';
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (request) => {
      if (request.input === '结束后的消息') {
        steerEmit = emitTest;
        emitTest?.({
          seq: 1,
          kind: 'turnStarted',
          steerId: request.steerId,
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          turnId: 2,
        });
        emitTest?.({
          seq: 1,
          kind: 'textDelta',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          turnId: 2,
          text: '新一轮',
        });
        return { outcome: 'started', turnId: 2 };
      }
      throw new Error('插话失败');
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.send('结束后的消息');
    });
    expect(result.current.running).toBe(true);

    await act(async () => {
      await result.current.send('新一轮补充');
    });

    expect(await screen.findByText('插话失败')).toBeInTheDocument();
    expect(result.current.running).toBe(true);
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      content: '新一轮补充',
      status: 'discarded',
    });

    act(() => {
      steerEmit?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '仍在答',
      });
    });
    const assistant = [...result.current.messages]
      .reverse()
      .find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.map((part) => part.text)).toEqual(['新一轮仍在答']);
      expect(assistant.streaming).toBe(true);
    }
  });

  it('补发取消后再次发送，不会把新一轮一起停掉', async () => {
    let sessionId = '';
    let firstSteerEmit: ((event: AgentEventDto) => void) | undefined;
    let secondSteerEmit: ((event: AgentEventDto) => void) | undefined;
    startAgent.mockImplementation((request) => {
      sessionId = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (request) => {
      if (request.input === '结束后的消息') {
        firstSteerEmit = emitTest;
        return { outcome: 'started', turnId: 2 };
      }
      secondSteerEmit = emitTest;
      emitTest?.({
        seq: 1,
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 3,
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    act(() => {
      void result.current.send('结束后的消息');
    });
    await waitFor(() => expect(steerAgent).toHaveBeenCalledTimes(1));

    await act(async () => {
      await result.current.cancel();
    });
    act(() => {
      firstSteerEmit?.({
        seq: 1,
        kind: 'turnStarted',
        steerId:
          result.current.messages.find((item) => item.role === 'system')?.role === 'system'
            ? result.current.messages.find((item) => item.role === 'system')!.steerId
            : null,
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
    });
    await waitFor(() => {
      expect(cancelAgent).toHaveBeenCalledWith(sessionId, 2);
    });
    cancelAgent.mockClear();

    await act(async () => {
      await result.current.send('取消后的新问题');
    });
    expect(secondSteerEmit).toBeDefined();
    expect(cancelAgent).not.toHaveBeenCalled();
    expect(result.current.running).toBe(true);
  });

  it('上一轮迟到的插话注入不会结束新一轮输出', async () => {
    let startEmit: ((event: AgentEventDto) => void) | undefined;
    let steerEmit: ((event: AgentEventDto) => void) | undefined;
    let session = '';
    startAgent.mockImplementation((request) => {
      startEmit = emitTest;
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    steerAgent.mockImplementation(async (request) => {
      steerEmit = emitTest;
      emitTest?.({
        seq: 1,
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新一轮',
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.send('结束后的消息');
    });
    const converted = result.current.messages.find(
      (item) => item.role === 'user' && item.content === '结束后的消息',
    );
    expect(converted).toBeDefined();
    const steerId = converted?.id ?? '';

    act(() => {
      startEmit?.({
        seq: 1,
        kind: 'steerInjected',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        steerIds: [steerId],
      });
      steerEmit?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '继续写',
      });
    });
    const last = result.current.messages.at(-1);
    expect(last?.role).toBe('assistant');
    if (last?.role === 'assistant') {
      expect(last.parts.map((part) => part.text)).toEqual(['新一轮继续写']);
      expect(last.streaming).toBe(true);
      expect(last.endedAt).toBeNull();
    }
    expect(result.current.running).toBe(true);
  });

  it.each(['', '   \n'])('空消息和仅含空白的消息不发送：「%s」', async (input) => {
    const { result } = await renderChat();
    await act(async () => {
      await result.current.send(input);
    });
    expect(startAgent).not.toHaveBeenCalled();
    expect(result.current.messages).toEqual([]);

    startAgent.mockImplementation(() => Promise.resolve({ turnId: 1 }));
    await act(async () => {
      void result.current.send('开始');
    });
    await act(async () => {
      await result.current.send(input);
    });
    expect(steerAgent).not.toHaveBeenCalled();
    expect(result.current.messages.some((item) => item.role === 'system')).toBe(false);
  });

  it('打开完成前不发送', async () => {
    let release: ((value: unknown) => void) | undefined;
    openAgentWorkspace.mockImplementation(
      () =>
        new Promise((resolve) => {
          release = resolve;
        }),
    );
    getAgentSession.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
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
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(openAgentWorkspace).toHaveBeenCalled());
    await act(async () => {
      expect(await result.current.send('问一句')).toBe(false);
    });
    expect(startAgent).not.toHaveBeenCalled();
    expect(result.current.sessionReady).toBe(false);
    await act(async () => {
      release?.({
        id: 's1',
        workspaceId: 'chat',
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
      });
    });
    await waitFor(() => expect(result.current.sessionReady).toBe(true));
  });

  it('计划模式发送后保留模式，并用 PlanUpdated 建立计划卡', async () => {
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'chat',
          title: '修复同步',
          summary: '核对文件后修改',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p1.md',
          progress: null,
        },
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
    });
    const { result } = await renderChat();
    act(() => {
      result.current.setMode('plan');
    });
    await act(async () => {
      await result.current.send('先做计划');
    });
    expect(startAgent).toHaveBeenCalledWith(expect.objectContaining({ mode: 'plan' }));
    expect(result.current.mode).toBe('plan');
    expect(result.current.plans).toEqual([
      expect.objectContaining({ id: 'p1', title: '修复同步', status: 'pending' }),
    ]);
  });

  it('运行中切换模式只影响下一次发送，当前轮模式保持不变', async () => {
    let session = '';
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      return Promise.resolve({ turnId: 1 });
    });
    const { result } = await renderChat();
    act(() => {
      result.current.setMode('plan');
    });
    act(() => {
      void result.current.send('先做计划');
    });
    await waitFor(() => expect(startAgent).toHaveBeenCalledTimes(1));
    expect(result.current.runningMode).toBe('plan');

    act(() => {
      result.current.setMode('execute');
    });
    await act(async () => {
      await result.current.send('补充当前计划');
    });
    expect(result.current.mode).toBe('execute');
    expect(result.current.runningMode).toBe('plan');

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    expect(result.current.runningMode).toBeUndefined();
  });

  it('当前轮结束后插话开启新一轮时采用该条消息的发送模式', async () => {
    let session = '';
    startAgent.mockImplementation(async (request) => {
      session = request.sessionId;
      return { turnId: startAgent.mock.calls.length };
    });
    steerAgent.mockImplementation(async () => {
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = await renderChat();
    act(() => {
      result.current.setMode('plan');
    });
    act(() => {
      void result.current.send('先做计划');
    });
    await waitFor(() => expect(result.current.runningMode).toBe('plan'));
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });

    act(() => {
      result.current.setMode('ask');
    });
    await act(async () => {
      await result.current.send('只回答问题');
    });
    expect(result.current.runningMode).toBe('ask');

    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        cancelled: false,
      });
    });
    expect(result.current.runningMode).toBeUndefined();
  });

  it('撤销计划后移除计划卡和计划标签数据', async () => {
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      const plan = {
        id: 'p1',
        workspaceId: 'chat',
        title: '修复同步',
        summary: '核对文件后修改',
        bodyAvailable: true,
        bodyPath: 'C:\\data\\plans\\p1.md',
        progress: null,
      };
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'planUpdated',
        plan: { ...plan, status: 'pending' },
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'planUpdated',
        plan: { ...plan, status: 'discarded' },
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
    });
    const { result } = await renderChat();
    act(() => {
      result.current.setMode('plan');
    });
    await act(async () => {
      await result.current.send('撤销计划');
    });
    expect(result.current.plans).toEqual([]);
  });

  it('询问模式发送时把 ask 传给后端', async () => {
    startAgent.mockImplementation(async (request) => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    const { result } = await renderChat();
    act(() => {
      result.current.setMode('ask');
    });
    await act(async () => {
      await result.current.send('只回答问题');
    });
    expect(startAgent).toHaveBeenCalledWith(expect.objectContaining({ mode: 'ask' }));
    expect(result.current.mode).toBe('ask');
  });

  it('计划卡只显示当前工作区的计划，切回对应工作区时恢复', async () => {
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'planUpdated',
        plan: {
          id: 'p-default',
          workspaceId: 'chat',
          title: '默认工作区计划',
          summary: '摘要',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p-default.md',
          progress: null,
        },
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
      return { turnId: 1 };
    });
    const { result } = await renderChat();
    await act(async () => {
      await result.current.send('生成计划');
    });
    expect(result.current.plans).toEqual([
      expect.objectContaining({ id: 'p-default', workspaceId: 'chat' }),
    ]);
    act(() => {
      result.current.selectWorkspace('other');
    });
    await waitFor(() => expect(result.current.workspaceId).toBe('other'));
    expect(result.current.plans).toEqual([]);
    act(() => {
      result.current.selectWorkspace('chat');
    });
    await waitFor(() =>
      expect(result.current.plans).toEqual([
        expect.objectContaining({ id: 'p-default', workspaceId: 'chat' }),
      ]),
    );
  });

  it('同一工作区连续收到计划更新时只保留一个当前计划', async () => {
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      for (const id of ['p1', 'p2']) {
        emitTest?.({
          seq: 1,
          ...base,
          kind: 'planUpdated',
          plan: {
            id,
            workspaceId: 'chat',
            title: id,
            summary: '摘要',
            status: 'pending',
            bodyAvailable: true,
            bodyPath: `C:\\data\\plans\\${id}.md`,
            progress: null,
          },
        });
      }
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
    });
    const { result } = await renderChat();
    await act(async () => {
      await result.current.send('生成计划');
    });
    expect(result.current.plans.map((plan) => plan.id)).toEqual(['p2']);
  });

  it('查看计划前重新读取文件状态，正文缺失时更新计划卡', async () => {
    startAgent.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'chat',
          title: '计划',
          summary: '摘要',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p1.md',
          progress: null,
        },
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
    });
    getAgentPlan.mockResolvedValue({
      plan: {
        id: 'p1',
        workspaceId: 'chat',
        title: '计划',
        summary: '摘要',
        status: 'pending',
        bodyAvailable: false,
        bodyPath: null,
        progress: null,
      },
      body: null,
    });
    const { result } = await renderChat();
    await act(async () => {
      await result.current.send('生成计划');
    });
    let detail: Awaited<ReturnType<typeof result.current.loadPlan>>;
    await act(async () => {
      detail = await result.current.loadPlan('p1');
    });
    expect(detail!).toEqual(expect.objectContaining({ bodyAvailable: false }));
    expect(result.current.plans[0]).toEqual(
      expect.objectContaining({ id: 'p1', bodyAvailable: false, bodyPath: null }),
    );
  });

  it('点击执行后切回执行模式，正常完成时移除计划卡', async () => {
    executeAgentPlan.mockImplementation(async (request) => {
      const base = {
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      };
      const plan = {
        id: 'p1',
        workspaceId: 'chat',
        title: '修复同步',
        summary: '核对文件后修改',
        bodyAvailable: true,
        bodyPath: 'C:\\data\\plans\\p1.md',
        progress: null,
      };
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'planUpdated',
        plan: { ...plan, status: 'running' },
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'planUpdated',
        plan: { ...plan, status: 'completed' },
      });
      emitTest?.({
        seq: 1,
        ...base,
        kind: 'turnFinished',
        cancelled: false,
      });
      return { turnId: 1 };
    });
    const { result } = await renderChat();
    act(() => {
      result.current.setMode('plan');
    });
    await act(async () => {
      await result.current.executePlan('p1');
    });
    expect(executeAgentPlan).toHaveBeenCalledWith(expect.objectContaining({ planId: 'p1' }));
    expect(result.current.mode).toBe('execute');
    expect(result.current.plans).toEqual([]);
    expect(result.current.messages.some((message) => message.role === 'user')).toBe(false);
  });

  it('忽略旧轮迟到的非终态计划事件，终态仍按计划 id 移除', async () => {
    const handlers: Array<(event: AgentEventDto) => void> = [];
    const sessions: string[] = [];
    startAgent.mockImplementation((request) => {
      handlers.push((event) => emitTest?.(event));
      sessions.push(request.sessionId);
      if (handlers.length === 1) {
        emitTest?.({
          seq: 1,
          kind: 'planUpdated',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          plan: {
            id: 'p1',
            workspaceId: 'chat',
            title: '新计划',
            summary: '摘要',
            status: 'pending',
            bodyAvailable: true,
            bodyPath: 'C:\\data\\plans\\p1.md',
            progress: null,
          },
        });
        return Promise.resolve();
      }
      return Promise.resolve({ turnId: 1 });
    });
    const { result } = await renderChat();
    await act(async () => {
      await result.current.send('生成计划');
    });

    act(() => {
      result.current.setMode('ask');
      void result.current.send('普通问题');
    });
    await waitFor(() => expect(startAgent).toHaveBeenCalledTimes(2));
    const base = {
      sessionId: sessions[0] ?? '',
      agentId: 'main',
      parentAgentId: null,
      turnId: 1,
    };
    act(() => {
      handlers[0]?.({
        ...base,
        seq: 1,
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'chat',
          title: '旧轮覆盖',
          summary: '旧摘要',
          status: 'running',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p1.md',
          progress: null,
        },
      });
      handlers[0]?.({
        ...base,
        seq: 1,
        kind: 'planUpdated',
        plan: {
          id: 'p2',
          workspaceId: 'chat',
          title: '旧轮新计划',
          summary: '旧摘要',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p2.md',
          progress: null,
        },
      });
    });
    expect(result.current.mode).toBe('ask');
    expect(result.current.plans).toEqual([
      expect.objectContaining({ id: 'p2', title: '旧轮新计划' }),
    ]);

    act(() => {
      handlers[0]?.({
        ...base,
        seq: 1,
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'chat',
          title: '旧轮覆盖',
          summary: '旧摘要',
          status: 'completed',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p1.md',
          progress: null,
        },
      });
    });
    expect(result.current.plans).toEqual([expect.objectContaining({ id: 'p2' })]);
  });

  it('手动点击执行时立即切换为执行模式', async () => {
    executeAgentPlan.mockImplementation(async (request) => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      return { turnId: 1 };
    });
    const { result } = await renderChat();
    act(() => {
      result.current.setMode('plan');
    });
    await act(async () => {
      await result.current.executePlan('p1');
    });
    expect(result.current.mode).toBe('execute');
  });

  it.each([
    { name: '命令返回先于开始与结束事件', eventFirst: false },
    { name: '开始与结束事件先于命令返回', eventFirst: true },
  ])('$name时界面状态一致', async ({ eventFirst }) => {
    let release: ((value: { turnId: number }) => void) | undefined;
    let session = '';
    const emitTurn = () => {
      emitTest?.({
        seq: 1,
        kind: 'turnStarted',
        steerId: null,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      });
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '答',
      });
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    };
    startAgent.mockImplementation((request) => {
      session = request.sessionId;
      if (eventFirst) emitTurn();
      return new Promise<{ turnId: number }>((resolve) => {
        release = resolve;
      });
    });
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(startAgent).toHaveBeenCalledTimes(1));
    expect(result.current.running).toBe(true);

    await act(async () => {
      if (!eventFirst) emitTurn();
      release?.({ turnId: 1 });
    });

    await waitFor(() => expect(result.current.running).toBe(false));
    expect(result.current.messages[0]).toMatchObject({ role: 'user', content: '问' });
    const assistant = result.current.messages[1];
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.map((part) => part.text)).toEqual(['答']);
      expect(assistant.streaming).toBe(false);
    }
  });

  it('打开会话时按双冒号恢复模型，且不把当前选择写回', async () => {
    const { result } = await renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });
    expect(updateAgentSession).not.toHaveBeenCalled();
  });

  it('切走再切回时仍能收到进行中的输出', async () => {
    const handlers = new Map<string, (event: AgentEventDto) => void>();
    subscribeAgent.mockImplementation(async (sessionId, onEvent) => {
      const handler = sequenced(onEvent);
      handlers.set(sessionId, handler);
      emitTest = handler;
    });
    startAgent.mockImplementation(async () => ({ turnId: 1 }));
    const { result } = await renderChat();
    await act(async () => {
      await result.current.send('后台继续');
    });
    act(() => {
      handlers.get('s1')?.({
        seq: 1,
        kind: 'turnStarted',
        steerId: null,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      });
    });
    act(() => {
      result.current.selectWorkspace('other');
    });
    await waitFor(() =>
      expect(subscribeAgent).toHaveBeenCalledWith('s-other', expect.any(Function)),
    );
    act(() => {
      handlers.get('s1')?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '还在写',
      });
    });
    act(() => {
      result.current.selectWorkspace('chat');
    });
    await waitFor(() => expect(result.current.workspaceId).toBe('chat'));
    await waitFor(() => {
      const assistant = result.current.messages.find((item) => item.role === 'assistant');
      expect(assistant?.role).toBe('assistant');
      if (assistant?.role === 'assistant') {
        expect(assistant.parts.some((part) => part.text === '还在写')).toBe(true);
      }
    });
    expect(result.current.running).toBe(true);
  });

  it('后台会话的用量事件不改当前用量条', async () => {
    const handlers = new Map<string, (event: AgentEventDto) => void>();
    subscribeAgent.mockImplementation(async (sessionId, onEvent) => {
      const handler = sequenced(onEvent);
      handlers.set(sessionId, handler);
      emitTest = handler;
    });
    getAgentUsage.mockImplementation(async (sessionId: string) => ({
      inputTokens: sessionId === 's1' ? 12 : 99,
      contextWindow: 128000,
      occupancy: null,
      totals: {
        inputTokens: sessionId === 's1' ? 12 : 99,
        outputTokens: 1,
        cacheHitTokens: null,
        cacheMissTokens: null,
      },
    }));
    const { result } = await renderChat();
    await waitFor(() => expect(result.current.usage?.inputTokens).toBe(12));
    act(() => {
      result.current.selectWorkspace('other');
    });
    await waitFor(() => expect(result.current.usage?.inputTokens).toBe(99));
    act(() => {
      handlers.get('s1')?.({
        seq: 1,
        kind: 'usage',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        usage: {
          inputTokens: 12,
          contextWindow: null,
          occupancy: null,
          totals: {
            inputTokens: 12,
            outputTokens: 1,
            cacheHitTokens: null,
            cacheMissTokens: null,
          },
        },
      });
    });
    expect(result.current.usage?.inputTokens).toBe(99);
  });

  it('切回已缓存会话后仍能加载更早历史', async () => {
    listAgentItems.mockImplementation(async (sessionId: string, beforeSeq?: number | null) => {
      if (sessionId !== 's1')
        return { items: [], hasMore: false, historySeq: 0, activeTurn: null, queuedSteers: [] };
      if (beforeSeq == null) {
        return {
          items: [
            {
              seq: 3,
              turnId: 2,
              kind: 'user',
              text: '第二轮',
              callId: null,
              name: null,
              arguments: null,
              output: null,
              isError: null,
              hidden: false,
              endsQuestion: false,
              waitingApproval: false,
              steerId: null,
              createdAt: 0,
            },
          ],
          hasMore: true,
          historySeq: 0,
          activeTurn: null,
          queuedSteers: [],
        };
      }
      return {
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '第一轮',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 0,
        activeTurn: null,
        queuedSteers: [],
      };
    });
    const { result } = await renderChat();
    await waitFor(() => expect(result.current.hasMoreHistory).toBe(true));
    act(() => {
      result.current.selectWorkspace('other');
    });
    await waitFor(() => expect(result.current.workspaceId).toBe('other'));
    act(() => {
      result.current.selectWorkspace('chat');
    });
    await waitFor(() => expect(result.current.messages[0]).toMatchObject({ content: '第二轮' }));
    expect(result.current.hasMoreHistory).toBe(true);
    await act(async () => {
      await result.current.loadMoreHistory();
    });
    expect(listAgentItems).toHaveBeenCalledWith('s1', 3);
    expect(result.current.messages[0]).toMatchObject({ content: '第一轮' });
  });

  it('启动时不传工作区 id，按打开接口恢复会话', async () => {
    const { result } = await renderChat();
    expect(openAgentWorkspace).toHaveBeenCalledWith(undefined);
    expect(result.current.workspaceId).toBe('chat');
    expect(result.current.sessionReady).toBe(true);
  });

  it('发送后立刻切走，命令仍打到原会话', async () => {
    let release: ((value: { turnId: number }) => void) | undefined;
    startAgent.mockImplementation(
      () =>
        new Promise<{ turnId: number }>((resolve) => {
          release = resolve;
        }),
    );
    const { result } = await renderChat();
    act(() => {
      void result.current.send('原会话');
    });
    await waitFor(() => expect(startAgent).toHaveBeenCalledTimes(1));
    act(() => {
      result.current.selectWorkspace('other');
    });
    await waitFor(() => expect(result.current.workspaceId).toBe('other'));
    await act(async () => {
      release?.({ turnId: 1 });
    });
    expect(startAgent).toHaveBeenCalledWith(expect.objectContaining({ sessionId: 's1' }));
    await waitFor(() => expect(result.current.running).toBe(false));
  });

  it('加载更早历史时切走不会插到新会话', async () => {
    let release:
      | ((value: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    listAgentItems.mockImplementation(async (sessionId: string, beforeSeq?: number) => {
      if (sessionId === 's1' && beforeSeq == null) {
        return {
          items: [
            {
              seq: 3,
              turnId: 2,
              kind: 'user',
              text: '第二轮',
              callId: null,
              name: null,
              arguments: null,
              output: null,
              isError: null,
              hidden: false,
              endsQuestion: false,
              waitingApproval: false,
              steerId: null,
              createdAt: 0,
            },
          ],
          hasMore: true,
          historySeq: 0,
          activeTurn: null,
          queuedSteers: [],
        };
      }
      if (sessionId === 's1' && beforeSeq === 3) {
        return new Promise((resolve) => {
          release = resolve;
        });
      }
      return { items: [], hasMore: false, historySeq: 0, activeTurn: null, queuedSteers: [] };
    });
    const { result } = await renderChat();
    await waitFor(() => expect(result.current.hasMoreHistory).toBe(true));
    act(() => {
      void result.current.loadMoreHistory();
    });
    await waitFor(() => expect(listAgentItems).toHaveBeenCalledWith('s1', 3));
    act(() => {
      result.current.selectWorkspace('other');
    });
    await waitFor(() => expect(result.current.workspaceId).toBe('other'));
    await act(async () => {
      release?.({
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '第一轮',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 0,
        activeTurn: null,
        queuedSteers: [],
      });
    });
    expect(
      result.current.messages.some((item) => item.role === 'user' && item.content === '第一轮'),
    ).toBe(false);
  });

  it('重开仍在运行的会话后能继续收事件', async () => {
    openAgentWorkspace.mockImplementation(async (workspaceId?: string) => ({
      id: workspaceId === 'other' ? 's-other' : 's1',
      workspaceId: workspaceId || 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockResolvedValue({
      activeTurn: 1,
      items: [
        {
          seq: 2,
          turnId: 1,
          kind: 'user',
          text: '继续',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 0,
      queuedSteers: [],
    });
    const { result } = await renderChat();
    expect(result.current.running).toBe(true);
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '还在写',
      });
    });
    await waitFor(() => {
      const assistant = result.current.messages.find((item) => item.role === 'assistant');
      expect(assistant?.role).toBe('assistant');
      if (assistant?.role === 'assistant') {
        expect(assistant.parts.some((part) => part.text === '还在写')).toBe(true);
      }
    });
  });

  it('打开期间先到的增量会在历史快照后补上且只出现一次', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        seq: 2,
        turnId: 1,
        text: '还在写',
      });
      return 1;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 2,
            turnId: 1,
            kind: 'user',
            text: '继续',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 1,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.filter((part) => part.text === '还在写')).toHaveLength(1);
    }
  });

  it('历史已经包含的增量不会在重放时再拼一次', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        seq: 3,
        turnId: 1,
        text: '你好',
      });
      onEvent({
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        seq: 5,
        turnId: 1,
        text: '继续',
      });
      return 2;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 2,
            turnId: 1,
            kind: 'user',
            text: '问',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
          {
            seq: 3,
            turnId: 1,
            kind: 'assistantText',
            text: '你好',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 4,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      const text = assistant.parts.map((part) => part.text).join('');
      expect(text).toBe('你好继续');
    }
  });

  it('打开期间先到的增量会在历史快照后补上且只出现一次', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        seq: 2,
        turnId: 1,
        text: '还在写',
      });
      return 1;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 2,
            turnId: 1,
            kind: 'user',
            text: '继续',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 1,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.filter((part) => part.text === '还在写')).toHaveLength(1);
    }
  });

  it('历史已经包含的增量不会在重放时再拼一次', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        seq: 3,
        turnId: 1,
        text: '你好',
      });
      onEvent({
        kind: 'textDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        seq: 5,
        turnId: 1,
        text: '继续',
      });
      return 2;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 2,
            turnId: 1,
            kind: 'user',
            text: '问',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
          {
            seq: 3,
            turnId: 1,
            kind: 'assistantText',
            text: '你好',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 4,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      const text = assistant.parts.map((part) => part.text).join('');
      expect(text).toBe('你好继续');
    }
  });

  it('用户改模型会写入当前会话', async () => {
    const { result } = await renderChat();
    act(() => {
      result.current.setCascaderValue(['deepseek::deepseek-flash', 'low']);
    });
    await waitFor(() =>
      expect(updateAgentSession).toHaveBeenCalledWith(
        expect.objectContaining({
          sessionId: 's1',
          model: 'deepseek-flash',
          reasoningEffort: 'low',
        }),
      ),
    );
  });

  it('空闲会话里没有结果的工具不会显示成功', async () => {
    listAgentItems.mockResolvedValue({
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '读一下',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'toolCall',
          text: null,
          callId: 'c1',
          name: 'read_file',
          arguments: '{}',
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 0,
      activeTurn: null,
      queuedSteers: [],
    });
    openAgentWorkspace.mockImplementation(async (workspaceId?: string) => ({
      id: 's1',
      workspaceId: workspaceId || 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    const { result } = await renderChat();
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts[0]).toMatchObject({
        kind: 'tool',
        toolStatus: 'error',
        output: '本轮已中断',
      });
    }
  });

  it('重开仍在等待审批的会话会恢复审批卡', async () => {
    openAgentWorkspace.mockImplementation(async (workspaceId?: string) => ({
      id: 's1',
      workspaceId: workspaceId || 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: {
        callId: 'c1',
        turnId: 1,
        approval: {
          kind: 'shell',
          command: 'echo hi',
          timeoutSeconds: 30,
          scripts: [],
          risks: [],
        },
      },
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockResolvedValue({
      activeTurn: 1,
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '跑一下',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'toolCall',
          text: null,
          callId: 'c1',
          name: 'run_shell',
          arguments: '{}',
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: true,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 0,
      queuedSteers: [],
    });
    const { result } = await renderChat();
    expect(result.current.running).toBe(true);
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
      callId: 'c1',
      approvalStatus: 'pending',
      toolStatus: 'loading',
      approval: { kind: 'shell', command: 'echo hi' },
    });
  });

  it('重开仍在等待提问的会话会恢复提问卡', async () => {
    openAgentWorkspace.mockImplementation(async (workspaceId?: string) => ({
      id: 's1',
      workspaceId: workspaceId || 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'ask',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      title: null,
      pendingQuestion: {
        callId: 'q1',
        turnId: 1,
        questions: [
          {
            question: '选哪个',
            options: [
              { label: '甲', recommended: true },
              { label: '乙', recommended: false },
            ],
            multiSelect: false,
          },
        ],
      },
    }));
    listAgentItems.mockResolvedValue({
      activeTurn: 1,
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '问问',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'toolCall',
          text: null,
          callId: 'q1',
          name: 'ask_question',
          arguments: '{}',
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 0,
      queuedSteers: [],
    });
    const { result } = await renderChat();
    expect(result.current.pendingQuestion?.callId).toBe('q1');
    expect(result.current.pendingQuestion?.questions[0]?.question).toBe('选哪个');
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.streaming).toBe(true);
      expect(assistant.endedAt).toBeNull();
      expect(assistant.parts[0]).toMatchObject({ kind: 'tool', toolStatus: 'loading' });
    }
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'toolFinished',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'q1',
        output: '问题 1：选哪个',
        isError: false,
        meta: { kind: 'question', answered: true, endedByMessage: false },
      });
      emitTest?.({
        seq: 1,
        kind: 'reasoningDelta',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '接着做',
      });
    });
    const resumed = result.current.messages.find((item) => item.role === 'assistant');
    expect(resumed?.role).toBe('assistant');
    if (resumed?.role === 'assistant') {
      expect(resumed.parts[0]).toMatchObject({ kind: 'tool', toolStatus: 'success' });
      expect(resumed.streaming).toBe(true);
      expect(resumed.endedAt).toBeNull();
    }
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    const finished = result.current.messages.find((item) => item.role === 'assistant');
    expect(finished?.role).toBe('assistant');
    if (finished?.role === 'assistant') {
      expect(finished.streaming).toBe(false);
      expect(finished.parts[0]).toMatchObject({ kind: 'tool', toolStatus: 'success' });
    }
  });

  it('重开后本轮结束时收掉仍在闪动的未完成提问', async () => {
    openAgentWorkspace.mockImplementation(async (workspaceId?: string) => ({
      id: 's1',
      workspaceId: workspaceId || 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'ask',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      title: null,
      pendingQuestion: {
        callId: 'q1',
        turnId: 1,
        questions: [
          {
            question: '选哪个',
            options: [
              { label: '甲', recommended: true },
              { label: '乙', recommended: false },
            ],
            multiSelect: false,
          },
        ],
      },
    }));
    listAgentItems.mockResolvedValue({
      activeTurn: 1,
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '问问',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'toolCall',
          text: null,
          callId: 'q1',
          name: 'ask_question',
          arguments: '{}',
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 0,
      queuedSteers: [],
    });
    const { result } = await renderChat();
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnFinished',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.streaming).toBe(false);
      expect(assistant.parts[0]).toMatchObject({
        kind: 'tool',
        toolStatus: 'error',
        output: '本轮已中断',
      });
      expect(assistant.interrupted).toBe(true);
    }
    expect(result.current.pendingQuestion).toBeUndefined();
  });

  it('用量事件直接更新用量条，不再立刻回读数据库', async () => {
    const { result } = await renderChat();
    const usageCalls = getAgentUsage.mock.calls.length;
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'turnStarted',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        steerId: null,
      });
      emitTest?.({
        seq: 1,
        kind: 'usage',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        usage: {
          inputTokens: 7,
          contextWindow: null,
          occupancy: null,
          totals: {
            inputTokens: 7,
            outputTokens: 2,
            cacheHitTokens: null,
            cacheMissTokens: null,
          },
        },
      });
    });
    expect(result.current.usage?.inputTokens).toBe(7);
    expect(result.current.usage?.contextWindow).toBe(128000);
    expect(result.current.usage?.totals.inputTokens).toBe(7);
    expect(getAgentUsage.mock.calls.length).toBe(usageCalls);
  });

  it('收到标题更新后记下会话标题', async () => {
    const { result } = await renderChat();
    expect(result.current.sessionTitle).toBeUndefined();
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'titleUpdated',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        title: '整理同步预览',
      });
    });
    expect(result.current.sessionTitle).toBe('整理同步预览');
  });

  it('重新打开时保留打开期间到达的新标题', async () => {
    const { result } = await renderChat();
    let release: ((value: unknown) => void) | undefined;
    openAgentWorkspace.mockImplementation(
      () =>
        new Promise((resolve) => {
          release = resolve;
        }),
    );
    getAgentSession.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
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
    act(() => {
      result.current.selectWorkspace('chat');
    });
    await waitFor(() => expect(result.current.sessionReady).toBe(false));
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'titleUpdated',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        title: '整理同步预览',
      });
    });
    expect(result.current.sessionTitle).toBeUndefined();
    await act(async () => {
      release?.({
        id: 's1',
        workspaceId: 'chat',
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
      });
    });
    await waitFor(() => expect(result.current.sessionReady).toBe(true));
    expect(result.current.sessionTitle).toBe('整理同步预览');
  });

  it('打开期间本轮结束且已被历史覆盖后不再显示运行中', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    getAgentSession.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'turnFinished',
        seq: 4,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      return 0;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '问',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
          {
            seq: 2,
            turnId: 1,
            kind: 'assistantText',
            text: '答完了',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 4,
        activeTurn: null,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    expect(rendered.result.current.running).toBe(false);
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.streaming).toBe(false);
      expect(assistant.parts.some((part) => part.text === '答完了')).toBe(true);
    }
  });

  it('打开期间标题已更新时显示最新标题', async () => {
    let releaseSession: ((value: unknown) => void) | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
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
    getAgentSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseSession = resolve;
        }),
    );
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseSession).toBeTypeOf('function'));
    act(() => {
      emitTest?.({
        kind: 'titleUpdated',
        seq: 1,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        title: '打开中的新标题',
      });
    });
    await act(async () => {
      releaseSession?.({
        id: 's1',
        workspaceId: 'chat',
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
        title: '稍早的标题',
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    expect(rendered.result.current.sessionTitle).toBe('打开中的新标题');
  });

  it('打开期间提问已回答后不再显示提问卡', async () => {
    let releaseSession: ((value: unknown) => void) | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'ask',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: {
        callId: 'q1',
        turnId: 1,
        questions: [
          {
            question: '选哪个',
            options: [
              { label: '甲', recommended: true },
              { label: '乙', recommended: false },
            ],
            multiSelect: false,
          },
        ],
      },
      title: null,
    }));
    listAgentItems.mockResolvedValue({
      activeTurn: 1,
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '问问',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'toolCall',
          text: null,
          callId: 'q1',
          name: 'ask_question',
          arguments: '{}',
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 2,
      queuedSteers: [],
    });
    getAgentSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseSession = resolve;
        }),
    );
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseSession).toBeTypeOf('function'));
    act(() => {
      emitTest?.({
        kind: 'toolFinished',
        seq: 3,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'q1',
        output: '甲',
        isError: false,
        meta: { kind: 'question', answered: true, endedByMessage: false },
      });
    });
    await act(async () => {
      releaseSession?.({
        id: 's1',
        workspaceId: 'chat',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        mode: 'ask',
        reasoningEnabled: true,
        reasoningEffort: 'high',
        currentPlan: null,
        activeTurn: 1,
        lastTurn: 1,
        pendingApproval: null,
        pendingQuestion: null,
        title: null,
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    expect(rendered.result.current.pendingQuestion).toBeUndefined();
  });

  it('打开期间提问已回答后不再显示提问卡', async () => {
    let releaseSession: ((value: unknown) => void) | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'ask',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: {
        callId: 'q1',
        turnId: 1,
        questions: [
          {
            question: '选哪个',
            options: [
              { label: '甲', recommended: true },
              { label: '乙', recommended: false },
            ],
            multiSelect: false,
          },
        ],
      },
      title: null,
    }));
    listAgentItems.mockResolvedValue({
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '问问',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'toolCall',
          text: null,
          callId: 'q1',
          name: 'ask_question',
          arguments: '{}',
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 2,
      activeTurn: 1,
    });
    getAgentSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseSession = resolve;
        }),
    );
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseSession).toBeTypeOf('function'));
    act(() => {
      emitTest?.({
        kind: 'toolFinished',
        seq: 3,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'q1',
        output: '甲',
        isError: false,
        meta: { kind: 'question', answered: true, endedByMessage: false },
      });
    });
    await act(async () => {
      releaseSession?.({
        id: 's1',
        workspaceId: 'chat',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        mode: 'ask',
        reasoningEnabled: true,
        reasoningEffort: 'high',
        currentPlan: null,
        activeTurn: 1,
        lastTurn: 1,
        pendingApproval: null,
        pendingQuestion: null,
        title: null,
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    expect(rendered.result.current.pendingQuestion).toBeUndefined();
  });

  it('打开期间审批已处理后不再显示待审批', async () => {
    let releaseSession: ((value: unknown) => void) | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: {
        callId: 'c1',
        turnId: 1,
        approval: {
          kind: 'shell',
          command: 'echo hi',
          timeoutSeconds: 30,
          scripts: [],
          risks: [],
        },
      },
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockResolvedValue({
      activeTurn: 1,
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '跑一下',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'toolCall',
          text: null,
          callId: 'c1',
          name: 'run_shell',
          arguments: '{}',
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: true,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 2,
      queuedSteers: [],
    });
    getAgentSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseSession = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      return 2;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseSession).toBeTypeOf('function'));
    act(() => {
      emitTest?.({
        kind: 'approvalResolved',
        seq: 3,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'c1',
        status: 'allowed',
      });
    });
    await act(async () => {
      releaseSession?.({
        id: 's1',
        workspaceId: 'chat',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        mode: 'execute',
        reasoningEnabled: true,
        reasoningEffort: 'high',
        currentPlan: null,
        activeTurn: 1,
        lastTurn: 1,
        pendingApproval: null,
        pendingQuestion: null,
        title: null,
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
      callId: 'c1',
      approvalStatus: 'allowed',
    });
  });

  it('已批准且仍在执行的工具重放后不显示待审批', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    getAgentSession.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'toolStarted',
        seq: 2,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'c1',
        name: 'run_shell',
        arguments: '{}',
        workspaceRoot: 'C:\\work',
      });
      onEvent({
        kind: 'approvalRequired',
        seq: 3,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'c1',
        approval: {
          kind: 'shell',
          command: 'echo hi',
          timeoutSeconds: 30,
          scripts: [],
          risks: [],
        },
      });
      onEvent({
        kind: 'approvalResolved',
        seq: 4,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'c1',
        status: 'allowed',
      });
      return 1;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '跑一下',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 1,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
      callId: 'c1',
      approvalStatus: 'allowed',
      toolStatus: 'loading',
    });
  });

  it('同一会话重叠打开时增量不丢失也不重复', async () => {
    let releaseFirst:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    let listCalls = 0;
    listAgentItems.mockImplementation(() => {
      listCalls += 1;
      if (listCalls === 1) {
        return new Promise((resolve) => {
          releaseFirst = resolve;
        });
      }
      return Promise.resolve({
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '问',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 1,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseFirst).toBeTypeOf('function'));
    act(() => {
      rendered.result.current.selectWorkspace('chat');
    });
    await waitFor(() => expect(listCalls).toBe(2));
    act(() => {
      emitTest?.({
        kind: 'textDelta',
        seq: 2,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '重叠增量',
      });
    });
    await act(async () => {
      releaseFirst?.({
        items: [],
        hasMore: false,
        historySeq: 0,
        activeTurn: null,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.filter((part) => part.text === '重叠增量')).toHaveLength(1);
    }
  });

  it('已缓存会话打开失败后仍保留期间的增量', async () => {
    const { result } = await renderChat();
    let rejectState: ((reason: Error) => void) | undefined;
    getAgentSession.mockImplementation(
      () =>
        new Promise((_, reject) => {
          rejectState = reject;
        }),
    );
    act(() => {
      result.current.selectWorkspace('chat');
    });
    await waitFor(() => expect(rejectState).toBeTypeOf('function'));
    act(() => {
      emitTest?.({
        kind: 'turnStarted',
        seq: 1,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        steerId: null,
      });
      emitTest?.({
        kind: 'textDelta',
        seq: 2,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '失败期间的增量',
      });
    });
    await act(async () => {
      rejectState?.(new Error('状态读取失败'));
    });
    await waitFor(() => expect(result.current.openFailed).toBe(true));
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.some((part) => part.text === '失败期间的增量')).toBe(true);
    }
  });

  it('打开期间本轮结束且已被历史覆盖后不再显示运行中', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    getAgentSession.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'turnFinished',
        seq: 4,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      return 0;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '问',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
          {
            seq: 2,
            turnId: 1,
            kind: 'assistantText',
            text: '答完了',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 4,
        activeTurn: null,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    expect(rendered.result.current.running).toBe(false);
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.streaming).toBe(false);
      expect(assistant.parts.some((part) => part.text === '答完了')).toBe(true);
    }
  });

  it('打开期间标题已更新时显示最新标题', async () => {
    let releaseSession: ((value: unknown) => void) | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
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
    getAgentSession.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseSession = resolve;
        }),
    );
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseSession).toBeTypeOf('function'));
    act(() => {
      emitTest?.({
        kind: 'titleUpdated',
        seq: 1,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        title: '打开中的新标题',
      });
    });
    await act(async () => {
      releaseSession?.({
        id: 's1',
        workspaceId: 'chat',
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
        title: '稍早的标题',
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    expect(rendered.result.current.sessionTitle).toBe('打开中的新标题');
  });

  it('已批准且仍在执行的工具重放后不显示待审批', async () => {
    let releaseList:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    getAgentSession.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    listAgentItems.mockImplementation(
      () =>
        new Promise((resolve) => {
          releaseList = resolve;
        }),
    );
    subscribeAgent.mockImplementation(async (_sessionId, onEvent) => {
      emitTest = sequenced(onEvent);
      onEvent({
        kind: 'toolStarted',
        seq: 2,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'c1',
        name: 'run_shell',
        arguments: '{}',
        workspaceRoot: 'C:\\work',
      });
      onEvent({
        kind: 'approvalRequired',
        seq: 3,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'c1',
        approval: {
          kind: 'shell',
          command: 'echo hi',
          timeoutSeconds: 30,
          scripts: [],
          risks: [],
        },
      });
      onEvent({
        kind: 'approvalResolved',
        seq: 4,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        callId: 'c1',
        status: 'allowed',
      });
      return 1;
    });
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseList).toBeTypeOf('function'));
    await act(async () => {
      releaseList?.({
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '跑一下',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 1,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role === 'assistant' && assistant.parts[0]).toMatchObject({
      callId: 'c1',
      approvalStatus: 'allowed',
      toolStatus: 'loading',
    });
  });

  it('同一会话重叠打开时增量不丢失也不重复', async () => {
    let releaseFirst:
      | ((page: {
          items: unknown[];
          hasMore: boolean;
          historySeq: number;
          activeTurn: number | null;
          queuedSteers: [];
        }) => void)
      | undefined;
    let listCalls = 0;
    listAgentItems.mockImplementation(() => {
      listCalls += 1;
      if (listCalls === 1) {
        return new Promise((resolve) => {
          releaseFirst = resolve;
        });
      }
      return Promise.resolve({
        items: [
          {
            seq: 1,
            turnId: 1,
            kind: 'user',
            text: '问',
            callId: null,
            name: null,
            arguments: null,
            output: null,
            isError: null,
            hidden: false,
            endsQuestion: false,
            waitingApproval: false,
            steerId: null,
            createdAt: 0,
          },
        ],
        hasMore: false,
        historySeq: 1,
        activeTurn: 1,
        queuedSteers: [],
      });
    });
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => expect(releaseFirst).toBeTypeOf('function'));
    act(() => {
      rendered.result.current.selectWorkspace('chat');
    });
    await waitFor(() => expect(listCalls).toBe(2));
    act(() => {
      emitTest?.({
        kind: 'textDelta',
        seq: 2,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '重叠增量',
      });
    });
    await act(async () => {
      releaseFirst?.({
        items: [],
        hasMore: false,
        historySeq: 0,
        activeTurn: null,
        queuedSteers: [],
      });
    });
    await waitFor(() => expect(rendered.result.current.sessionReady).toBe(true));
    const assistant = rendered.result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.filter((part) => part.text === '重叠增量')).toHaveLength(1);
    }
  });

  it('已缓存会话打开失败后仍保留期间的增量', async () => {
    const { result } = await renderChat();
    let rejectState: ((reason: Error) => void) | undefined;
    getAgentSession.mockImplementation(
      () =>
        new Promise((_, reject) => {
          rejectState = reject;
        }),
    );
    act(() => {
      result.current.selectWorkspace('chat');
    });
    await waitFor(() => expect(rejectState).toBeTypeOf('function'));
    act(() => {
      emitTest?.({
        kind: 'turnStarted',
        seq: 1,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        steerId: null,
      });
      emitTest?.({
        kind: 'textDelta',
        seq: 2,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '失败期间的增量',
      });
    });
    await act(async () => {
      rejectState?.(new Error('状态读取失败'));
    });
    await waitFor(() => expect(result.current.openFailed).toBe(true));
    const assistant = result.current.messages.find((item) => item.role === 'assistant');
    expect(assistant?.role).toBe('assistant');
    if (assistant?.role === 'assistant') {
      expect(assistant.parts.some((part) => part.text === '失败期间的增量')).toBe(true);
    }
  });

  it('打开失败时保留当前会话标题', async () => {
    const { result } = await renderChat();
    await waitFor(() => expect(result.current.sessionReady).toBe(true));
    act(() => {
      emitTest?.({
        seq: 1,
        kind: 'titleUpdated',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        title: '聊天标题',
      });
    });
    expect(result.current.sessionTitle).toBe('聊天标题');
    openAgentWorkspace.mockRejectedValueOnce(new Error('工作区不可用'));
    await act(async () => {
      result.current.selectWorkspace('other');
    });
    await waitFor(() => expect(result.current.openFailed).toBe(true));
    expect(result.current.sessionReady).toBe(false);
    expect(result.current.sessionTitle).toBe('聊天标题');
    expect(result.current.workspaceId).toBe('chat');
  });

  it('打开历史页时还原仍在排队的插话，注入后回复出现在插话下方', async () => {
    listAgentItems.mockResolvedValue({
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '问',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
        {
          seq: 2,
          turnId: 1,
          kind: 'assistantText',
          text: '先答',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 4,
      activeTurn: 1,
      queuedSteers: [
        {
          steerId: 'st-open',
          text: '补充一句',
          waitingApproval: true,
          endsQuestion: false,
        },
      ],
    });
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    const { result } = await renderChat();
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      steerId: 'st-open',
      content: '补充一句',
      status: 'queued',
      waitingApproval: true,
    });
    act(() => {
      emitTest?.({
        kind: 'steerInjected',
        seq: 5,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        steerIds: ['st-open'],
      });
      emitTest?.({
        kind: 'textDelta',
        seq: 6,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '插话后',
      });
    });
    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'system',
      'assistant',
    ]);
    expect(result.current.messages[2]).toMatchObject({ status: 'injected' });
    const reply = result.current.messages[3];
    expect(reply?.role).toBe('assistant');
    if (reply?.role === 'assistant') {
      expect(reply.parts.some((part) => part.text === '插话后')).toBe(true);
    }
  });

  it('打开历史页时还原的排队插话可标成未生效', async () => {
    listAgentItems.mockResolvedValue({
      items: [
        {
          seq: 1,
          turnId: 1,
          kind: 'user',
          text: '问',
          callId: null,
          name: null,
          arguments: null,
          output: null,
          isError: null,
          hidden: false,
          endsQuestion: false,
          waitingApproval: false,
          steerId: null,
          createdAt: 0,
        },
      ],
      hasMore: false,
      historySeq: 3,
      activeTurn: 1,
      queuedSteers: [
        {
          steerId: 'st-drop',
          text: '不要带入',
          waitingApproval: false,
          endsQuestion: false,
        },
      ],
    });
    openAgentWorkspace.mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: 1,
      lastTurn: 1,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }));
    const { result } = await renderChat();
    act(() => {
      emitTest?.({
        kind: 'steerDiscarded',
        seq: 4,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        steerIds: ['st-drop'],
      });
    });
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      steerId: 'st-drop',
      status: 'discarded',
    });
  });

  it('steerQueued 能重建缺失的排队气泡，重复事件和已转成用户消息时不重复添加', async () => {
    const { result } = await renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    const queued = {
      kind: 'steerQueued' as const,
      seq: 2,
      sessionId: 's1',
      agentId: 'main',
      parentAgentId: null,
      steerId: 'st-rebuild',
      text: '刷新后补回',
      waitingApproval: false,
      endsQuestion: false,
    };
    act(() => {
      emitTest?.(queued);
      emitTest?.({ ...queued, seq: 3 });
    });
    expect(result.current.messages.filter((item) => item.role === 'system')).toHaveLength(1);
    expect(result.current.messages.find((item) => item.role === 'system')).toMatchObject({
      steerId: 'st-rebuild',
      content: '刷新后补回',
      status: 'queued',
    });
    act(() => {
      emitTest?.({
        kind: 'turnStarted',
        seq: 4,
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        steerId: 'st-rebuild',
      });
      emitTest?.({ ...queued, seq: 5 });
    });
    expect(result.current.messages.filter((item) => item.role === 'system')).toHaveLength(0);
    expect(
      result.current.messages.filter((item) => item.role === 'user' && item.id === 'st-rebuild'),
    ).toHaveLength(1);
  });
});
