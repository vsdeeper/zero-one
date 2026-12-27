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

import { cancelAgent, executeAgentPlan, getAgentPlan, startAgent, steerAgent } from './agent';
import { addWorkspace, listWorkspaces, relocateWorkspace, removeWorkspace } from './workspace';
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
        workspaceId: 'w1',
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
        workspaceId: 'w1',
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
        workspaceId: 'w1',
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

  it('把询问和计划模式作为独立参数传给后端', async () => {
    invokeMock.mockResolvedValue(undefined);
    await startAgent(
      {
        sessionId: 's1',
        turnId: 1,
        input: '先做计划',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        baseUrl: null,
        reasoningEnabled: false,
        reasoningEffort: null,
        maxOutputTokens: null,
        workspaceId: 'w1',
        mode: 'plan',
      },
      vi.fn(),
    );
    expect(invokeMock).toHaveBeenCalledWith(
      'agent_start',
      expect.objectContaining({
        mode: 'plan',
        request: expect.not.objectContaining({ mode: expect.anything() }),
      }),
    );
  });

  it('读取计划并用 Channel 执行计划', async () => {
    invokeMock
      .mockResolvedValueOnce({ plan: { id: 'p1', title: '计划' }, body: '正文' })
      .mockResolvedValueOnce(undefined);
    await expect(getAgentPlan('s1', 'p1')).resolves.toEqual({
      plan: { id: 'p1', title: '计划' },
      body: '正文',
    });
    expect(invokeMock).toHaveBeenLastCalledWith('agent_get_plan', {
      sessionId: 's1',
      planId: 'p1',
    });
    await executeAgentPlan(
      {
        sessionId: 's1',
        planId: 'p1',
        turnId: 2,
        providerId: 'deepseek',
        model: 'deepseek-flash',
        baseUrl: null,
        reasoningEnabled: false,
        reasoningEffort: null,
        maxOutputTokens: null,
      },
      vi.fn(),
    );
    expect(invokeMock).toHaveBeenLastCalledWith(
      'agent_execute_plan',
      expect.objectContaining({ request: expect.objectContaining({ planId: 'p1' }) }),
    );
  });

  it('插话带上 request 与 Channel，并返回处理结果', async () => {
    invokeMock.mockImplementation(
      async (_command: string, args: { channel: InstanceType<typeof ChannelMock> }) => {
        args.channel.onmessage({
          kind: 'steerQueued',
          sessionId: 's1',
          agentId: 'main',
          parentAgentId: null,
          steerId: 'st1',
          text: '补充',
        });
        return 'queued';
      },
    );
    const onEvent = vi.fn();
    const outcome = await steerAgent(
      {
        sessionId: 's1',
        steerId: 'st1',
        turnId: 1,
        expectRunning: true,
        input: '补充',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        baseUrl: null,
        reasoningEnabled: false,
        reasoningEffort: null,
        maxOutputTokens: null,
        workspaceId: 'w1',
      },
      onEvent,
    );
    expect(outcome).toBe('queued');
    expect(invokeMock).toHaveBeenCalledWith(
      'agent_steer',
      expect.objectContaining({
        request: expect.objectContaining({ steerId: 'st1', input: '补充' }),
        channel: expect.any(ChannelMock),
      }),
    );
    expect(onEvent).toHaveBeenCalledWith(expect.objectContaining({ kind: 'steerQueued' }));
  });

  it('插话失败时归一为 IpcError', async () => {
    invokeMock.mockRejectedValue({ code: 'invalid_argument', message: '工作区不可用' });
    const error = await steerAgent(
      {
        sessionId: 's1',
        steerId: 'st1',
        turnId: 2,
        expectRunning: false,
        input: '补充',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        baseUrl: null,
        reasoningEnabled: false,
        reasoningEffort: null,
        maxOutputTokens: null,
        workspaceId: 'w1',
      },
      vi.fn(),
    ).catch((item: unknown) => item);
    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({ code: 'invalid_argument', message: '工作区不可用' });
  });
});

describe('workspace api', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(undefined);
  });

  it('调用工作区的列出、添加、移除和重新指定路径命令', async () => {
    await listWorkspaces();
    expect(invokeMock).toHaveBeenCalledWith('workspace_list', undefined);

    await addWorkspace('D:\\work\\project');
    expect(invokeMock).toHaveBeenCalledWith('workspace_add', { rootPath: 'D:\\work\\project' });

    await removeWorkspace('w1');
    expect(invokeMock).toHaveBeenCalledWith('workspace_remove', { id: 'w1' });

    await relocateWorkspace('w1', 'D:\\work\\moved');
    expect(invokeMock).toHaveBeenCalledWith('workspace_relocate', {
      id: 'w1',
      rootPath: 'D:\\work\\moved',
    });
  });
});
