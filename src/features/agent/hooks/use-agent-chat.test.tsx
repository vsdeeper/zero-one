import { act, renderHook, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createWrapper } from '@tests/render';
import { setProvidersSettings } from '@/components/model-providers/store';
import type { AgentEventDto } from '@/lib/api';

const { startAgent, cancelAgent } = vi.hoisted(() => ({
  startAgent: vi.fn(),
  cancelAgent: vi.fn(async () => undefined),
}));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return { ...actual, startAgent, cancelAgent };
});

import { useAgentChat } from './use-agent-chat';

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
    cancelAgent.mockReset();
    await setProvidersSettings({ items: [{ id: 'deepseek', models: [flashModel] }] });
  });

  it('发送后把流式事件写进助手消息', async () => {
    startAgent.mockImplementation(async (_request, onEvent) => {
      onEvent({
        kind: 'reasoningDelta',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        text: '想',
      });
      onEvent({
        kind: 'textDelta',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        text: '答',
      });
      onEvent({
        kind: 'turnFinished',
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        cancelled: false,
      });
    });

    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    act(() => {
      result.current.setDraft('问一句');
    });
    await act(async () => {
      await result.current.send('问一句');
    });

    await waitFor(() => {
      expect(result.current.running).toBe(false);
    });
    expect(result.current.draft).toBe('');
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
        turnId: 1,
        reasoningEnabled: true,
        reasoningEffort: 'high',
        maxOutputTokens: 8192,
      }),
      expect.any(Function),
    );
  });

  it('交错到达的思考与正文保持独立分段', async () => {
    startAgent.mockImplementation(async (_request, onEvent) => {
      const base = {
        sessionId: _request.sessionId,
        agentId: 'main',
        parentAgentId: null,
      };
      onEvent({ ...base, kind: 'reasoningDelta', text: '先看' });
      onEvent({ ...base, kind: 'reasoningDelta', text: '结构' });
      onEvent({ ...base, kind: 'textDelta', text: '中间' });
      onEvent({ ...base, kind: 'reasoningDelta', text: '再核对' });
      onEvent({ ...base, kind: 'textDelta', text: '结论' });
      onEvent({ ...base, kind: 'turnFinished', cancelled: false });
    });

    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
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
    startAgent.mockResolvedValue(undefined);
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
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
      expect.any(Function),
    );
  });

  it('清空模型后不再回落到默认项', async () => {
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });
    act(() => {
      result.current.setSelectedModel(null);
    });
    expect(result.current.modelValue).toBeUndefined();
  });

  it('已选模型从配置中消失后回落默认项', async () => {
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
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
    startAgent.mockImplementation(
      (request) =>
        new Promise<void>((resolve) => {
          sessionId = request.sessionId;
          finish = resolve;
        }),
    );
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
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

  it('同一轮重复发送只会启动一次', async () => {
    startAgent.mockImplementation(
      () =>
        new Promise<void>(() => {
          /* 卡住第一轮，模拟 loading 尚未生效 */
        }),
    );
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      void result.current.send('一次');
      void result.current.send('二次');
    });

    expect(startAgent).toHaveBeenCalledTimes(1);
    expect(result.current.messages.filter((item) => item.role === 'user')).toHaveLength(1);
    expect(result.current.messages[0]).toMatchObject({ role: 'user', content: '一次' });
  });

  it('流失败时错误事件与命令拒绝只提示一次', async () => {
    startAgent.mockImplementation(async (request, onEvent) => {
      onEvent({
        kind: 'error',
        sessionId: request.sessionId,
        agentId: 'main',
        parentAgentId: null,
        message: '模型挂了',
      });
      throw new Error('模型挂了');
    });
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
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
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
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

  it('命令先拒绝时迟到的错误与增量不重复提示、不改写本轮消息', async () => {
    let emit: ((event: AgentEventDto) => void) | undefined;
    let sessionId = '';
    startAgent.mockImplementation(async (request, onEvent) => {
      emit = onEvent;
      sessionId = request.sessionId;
      throw new Error('模型挂了');
    });
    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
    await waitFor(() => {
      expect(result.current.modelValue).toBe('deepseek::deepseek-flash');
    });

    await act(async () => {
      await result.current.send('问一句');
    });

    expect(await screen.findByText('模型挂了')).toBeInTheDocument();
    expect(document.querySelectorAll('.ant-message-notice')).toHaveLength(1);

    act(() => {
      emit?.({
        kind: 'error',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
        message: '模型挂了',
      });
      emit?.({
        kind: 'textDelta',
        sessionId,
        agentId: 'main',
        parentAgentId: null,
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
    startAgent.mockImplementation(async (request, onEvent) => {
      handlers.push(onEvent);
      sessionId = request.sessionId;
      if (handlers.length === 1) {
        onEvent({
          kind: 'textDelta',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          text: '第一轮',
        });
        onEvent({
          kind: 'turnFinished',
          sessionId: request.sessionId,
          agentId: 'main',
          parentAgentId: null,
          cancelled: false,
        });
        return;
      }
      await new Promise<void>(() => {
        /* 卡住第二轮，方便投递第一轮迟到事件 */
      });
    });

    const { result } = renderHook(() => useAgentChat(), { wrapper: createWrapper() });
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
});
