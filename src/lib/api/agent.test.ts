import { beforeEach, describe, expect, it, vi } from 'vitest';

const { invokeMock, ChannelMock } = vi.hoisted(() => {
  class ChannelMock<T> {
    onmessage: (event: T) => void;
    constructor(onmessage?: (event: T) => void) {
      this.onmessage = onmessage ?? (() => undefined);
    }
  }
  return { invokeMock: vi.fn(), ChannelMock };
});

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
  Channel: ChannelMock,
}));

import { cancelAgent, startAgent } from './agent';
import { IpcError } from './ipc';

describe('agent api', () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it('启动时带上 request 与 Channel，并把事件交给回调', async () => {
    invokeMock.mockImplementation(
      async (_command: string, args: { channel: InstanceType<typeof ChannelMock> }) => {
        args.channel.onmessage({
          kind: 'textDelta',
          sessionId: 's1',
          agentId: 'main',
          parentAgentId: null,
          text: '你好',
        });
      },
    );
    const onEvent = vi.fn();
    await startAgent(
      {
        sessionId: 's1',
        turnId: 1,
        input: '在吗',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        baseUrl: 'https://api.deepseek.com',
        reasoningEnabled: true,
        reasoningEffort: 'high',
        maxOutputTokens: 8192,
      },
      onEvent,
    );
    expect(invokeMock).toHaveBeenCalledWith(
      'agent_start',
      expect.objectContaining({
        request: expect.objectContaining({ sessionId: 's1', input: '在吗' }),
      }),
    );
    expect(onEvent).toHaveBeenCalledWith(
      expect.objectContaining({ kind: 'textDelta', text: '你好' }),
    );
  });

  it('启动失败时归一为 IpcError', async () => {
    invokeMock.mockRejectedValue({ code: 'secret', message: '凭据错误: 未配置 API 密钥' });
    const error = await startAgent(
      {
        sessionId: 's1',
        turnId: 1,
        input: '在吗',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        baseUrl: null,
        reasoningEnabled: false,
        reasoningEffort: null,
        maxOutputTokens: null,
      },
      vi.fn(),
    ).catch((item: unknown) => item);
    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({ code: 'secret' });
  });

  it('非结构化失败时错误码为 null', async () => {
    invokeMock.mockRejectedValue('channel closed');
    const error = await startAgent(
      {
        sessionId: 's1',
        turnId: 1,
        input: '在吗',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        baseUrl: null,
        reasoningEnabled: false,
        reasoningEffort: null,
        maxOutputTokens: null,
      },
      vi.fn(),
    ).catch((item: unknown) => item);
    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({ code: null, message: 'channel closed' });
  });

  it('取消命令带上 sessionId 与 turnId', async () => {
    invokeMock.mockResolvedValue(undefined);
    await cancelAgent('s1', 1);
    expect(invokeMock).toHaveBeenCalledWith('agent_cancel', { sessionId: 's1', turnId: 1 });
  });
});
