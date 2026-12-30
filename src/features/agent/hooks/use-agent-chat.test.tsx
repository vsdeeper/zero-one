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
} = vi.hoisted(() => ({
  startAgent: vi.fn(),
  subscribeAgent: vi.fn(),
  cancelAgent: vi.fn(async () => undefined),
  steerAgent: vi.fn(),
  executeAgentPlan: vi.fn(),
  getAgentPlan: vi.fn(),
  approveAgent: vi.fn(async () => undefined),
  answerAgent: vi.fn(async () => undefined),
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
  };
});

import { useAgentChat } from './use-agent-chat';

let emitTest: ((event: AgentEventDto) => void) | undefined;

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
      emitTest = onEvent;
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
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [flashModel] }] });
  });

  function renderChat() {
    const rendered = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    act(() => {
      rendered.result.current.selectWorkspace('default');
    });
    return rendered;
  }

  it('发送后把流式事件写进助手消息', async () => {
    startAgent.mockImplementation(async (_request) => {
      emitTest?.({
        kind: 'reasoningDelta',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '想',
      });
      emitTest?.({
        kind: 'textDelta',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '答',
      });
      emitTest?.({
        kind: 'turnFinished',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      return { turnId: 1 };
    });

    const { result } = renderChat();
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
      emitTest?.({ ...base, kind: 'reasoningDelta', text: '先看' });
      emitTest?.({ ...base, kind: 'reasoningDelta', text: '结构' });
      emitTest?.({ ...base, kind: 'textDelta', text: '中间' });
      emitTest?.({ ...base, kind: 'reasoningDelta', text: '再核对' });
      emitTest?.({ ...base, kind: 'textDelta', text: '结论' });
      emitTest?.({ ...base, kind: 'turnFinished', cancelled: false });
      return { turnId: 1 };
    });

    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });
    act(() => {
      result.current.setSelectedModel(null);
    });
    expect(result.current.modelValue).toBeUndefined();
  });

  it('已选模型从配置中消失后回落默认项', async () => {
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
        kind: 'error',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        message: '模型挂了',
      });
      throw new Error('模型挂了');
    });
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
      emitTest = onEvent;
    });
    const { result } = renderChat();
    await waitFor(() => expect(subscribeAgent).toHaveBeenCalledTimes(1));

    startAgent.mockImplementation(async (request) => {
      emitTest?.({
        kind: 'textDelta',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '答',
      });
      emitTest?.({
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
        kind: 'error',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        message: '模型挂了',
      });
      emitTest?.({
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
          kind: 'textDelta',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          turnId: 1,
          text: '第一轮',
        });
        emitTest?.({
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

    const { result } = renderChat();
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
    const { result } = renderChat();
    act(() => {
      void result.current.send('查代码');
    });
    await waitFor(() => {
      expect(emitTest).toBeDefined();
    });
    const base = () => ({ sessionId: session, agentId: 'main', parentAgentId: null, turnId: 1 });
    act(() => {
      emitTest?.({
        ...base(),
        agentId: 'sub',
        kind: 'toolStarted',
        callId: 'other',
        name: 'read_file',
        arguments: '{}',
        workspaceRoot: 'D:\\work\\zero-one',
      });
      emitTest?.({
        ...base(),
        kind: 'toolStarted',
        callId: 'c1',
        name: 'read_file',
        arguments: '{"path":"a.rs"}',
        workspaceRoot: 'D:\\work\\zero-one',
      });
      emitTest?.({
        ...base(),
        kind: 'toolFinished',
        callId: 'c1',
        output: '内容',
        isError: false,
        meta: null,
      });
      emitTest?.({ ...base(), kind: 'limitReached' });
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
    const { result } = renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    const base = () => ({ sessionId: session, agentId: 'main', parentAgentId: null, turnId: 1 });
    act(() => {
      emitTest?.({ ...base(), kind: 'textDelta', text: '插话前' });
    });
    await act(async () => {
      await result.current.send('插话内容');
    });
    const steer = result.current.messages.find((item) => item.role === 'system');
    expect(steer).toMatchObject({ content: '插话内容', status: 'queued' });
    const steerId = steer?.role === 'system' ? steer.steerId : '';

    act(() => {
      emitTest?.({ ...base(), kind: 'textDelta', text: '仍在输出' });
    });
    expect(result.current.messages.map((item) => item.role)).toEqual([
      'user',
      'assistant',
      'system',
    ]);

    act(() => {
      emitTest?.({ ...base(), kind: 'steerInjected', steerIds: [steerId] });
      emitTest?.({ ...base(), kind: 'textDelta', text: '插话后' });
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
    const { result } = renderChat();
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
        kind: 'steerDiscarded',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        steerIds: [steerId],
      });
      emitTest?.({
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
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      emitTest?.({
        kind: 'textDelta',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新一轮',
      });
      emitTest?.({
        kind: 'turnFinished',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        cancelled: false,
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = renderChat();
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
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      emitTest?.({
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新一轮',
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = renderChat();
    act(() => {
      void result.current.send('问');
    });
    await waitFor(() => expect(result.current.running).toBe(true));
    await act(async () => {
      await result.current.send('结束后的消息');
    });

    act(() => {
      startEmit?.({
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

    const { result } = renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('第一问');
    });
    expect(result.current.running).toBe(true);
    act(() => {
      handlers[0]?.({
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

    const { result } = renderChat();
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('第一问');
    });
    act(() => {
      handlers[0]?.({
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
        kind: 'textDelta',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '旧回复',
      });
      handlers[0]?.({
        kind: 'turnFinished',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      handlers[1]?.({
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
    const { result } = renderChat();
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
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '晚到的回复',
      });
      steerEmit?.({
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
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
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = renderChat();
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
    const { result } = renderChat();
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
          kind: 'turnStarted',
          steerId: request.steerId,
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          turnId: 2,
        });
        emitTest?.({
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
    const { result } = renderChat();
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
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 3,
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = renderChat();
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
        kind: 'turnStarted',
        steerId: request.steerId,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
      });
      emitTest?.({
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 2,
        text: '新一轮',
      });
      return { outcome: 'started', turnId: 2 };
    });
    const { result } = renderChat();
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
        kind: 'steerInjected',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        steerIds: [steerId],
      });
      steerEmit?.({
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
    const { result } = renderChat();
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

  it('未选择工作区时不发送并提示', async () => {
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await act(async () => {
      await result.current.send('问一句');
    });
    expect(startAgent).not.toHaveBeenCalled();
    expect(await screen.findByText('请先选择工作区')).toBeInTheDocument();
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
        ...base,
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'default',
          title: '修复同步',
          summary: '核对文件后修改',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p1.md',
          progress: null,
        },
      });
      emitTest?.({ ...base, kind: 'turnFinished', cancelled: false });
    });
    const { result } = renderChat();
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
    const { result } = renderChat();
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
    const { result } = renderChat();
    act(() => {
      result.current.setMode('plan');
    });
    act(() => {
      void result.current.send('先做计划');
    });
    await waitFor(() => expect(result.current.runningMode).toBe('plan'));
    act(() => {
      emitTest?.({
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
        workspaceId: 'default',
        title: '修复同步',
        summary: '核对文件后修改',
        bodyAvailable: true,
        bodyPath: 'C:\\data\\plans\\p1.md',
        progress: null,
      };
      emitTest?.({ ...base, kind: 'planUpdated', plan: { ...plan, status: 'pending' } });
      emitTest?.({ ...base, kind: 'planUpdated', plan: { ...plan, status: 'discarded' } });
      emitTest?.({ ...base, kind: 'turnFinished', cancelled: false });
    });
    const { result } = renderChat();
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
        kind: 'turnFinished',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
    });
    const { result } = renderChat();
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
        ...base,
        kind: 'planUpdated',
        plan: {
          id: 'p-other',
          workspaceId: 'other',
          title: '另一工作区',
          summary: '摘要',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p-other.md',
          progress: null,
        },
      });
      emitTest?.({ ...base, kind: 'turnFinished', cancelled: false });
    });
    const { result } = renderChat();
    await act(async () => {
      await result.current.send('生成计划');
    });
    expect(result.current.plans).toEqual([]);
    act(() => {
      result.current.selectWorkspace('other');
    });
    expect(result.current.plans).toEqual([
      expect.objectContaining({ id: 'p-other', workspaceId: 'other' }),
    ]);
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
          ...base,
          kind: 'planUpdated',
          plan: {
            id,
            workspaceId: 'default',
            title: id,
            summary: '摘要',
            status: 'pending',
            bodyAvailable: true,
            bodyPath: `C:\\data\\plans\\${id}.md`,
            progress: null,
          },
        });
      }
      emitTest?.({ ...base, kind: 'turnFinished', cancelled: false });
    });
    const { result } = renderChat();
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
        ...base,
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'default',
          title: '计划',
          summary: '摘要',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p1.md',
          progress: null,
        },
      });
      emitTest?.({ ...base, kind: 'turnFinished', cancelled: false });
    });
    getAgentPlan.mockResolvedValue({
      plan: {
        id: 'p1',
        workspaceId: 'default',
        title: '计划',
        summary: '摘要',
        status: 'pending',
        bodyAvailable: false,
        bodyPath: null,
        progress: null,
      },
      body: null,
    });
    const { result } = renderChat();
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
        workspaceId: 'default',
        title: '修复同步',
        summary: '核对文件后修改',
        bodyAvailable: true,
        bodyPath: 'C:\\data\\plans\\p1.md',
        progress: null,
      };
      emitTest?.({ ...base, kind: 'planUpdated', plan: { ...plan, status: 'running' } });
      emitTest?.({ ...base, kind: 'planUpdated', plan: { ...plan, status: 'completed' } });
      emitTest?.({ ...base, kind: 'turnFinished', cancelled: false });
      return { turnId: 1 };
    });
    const { result } = renderChat();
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
          kind: 'planUpdated',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          plan: {
            id: 'p1',
            workspaceId: 'default',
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
    const { result } = renderChat();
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
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'default',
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
        kind: 'planUpdated',
        plan: {
          id: 'p2',
          workspaceId: 'default',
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
        kind: 'planUpdated',
        plan: {
          id: 'p1',
          workspaceId: 'default',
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
        kind: 'turnFinished',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        cancelled: false,
      });
      return { turnId: 1 };
    });
    const { result } = renderChat();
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
        kind: 'turnStarted',
        steerId: null,
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
      });
      emitTest?.({
        kind: 'textDelta',
        sessionId: session,
        agentId: 'main',
        parentAgentId: null,
        turnId: 1,
        text: '答',
      });
      emitTest?.({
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
    const { result } = renderChat();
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
});
