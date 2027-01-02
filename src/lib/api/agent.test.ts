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

import {
  cancelAgent,
  executeAgentPlan,
  getAgentPlan,
  getAgentStoreGeneration,
  startAgent,
  steerAgent,
  subscribeAgent,
} from './agent';
import {
  addWorkspace,
  archiveWorkspace,
  listWorkspaces,
  getWorkspaceGitBranch,
  relocateWorkspace,
  removeWorkspace,
} from './workspace';
import { IpcError } from './ipc';

const startRequest = {
  sessionId: 's1',
  input: '在吗',
  providerId: 'deepseek',
  model: 'deepseek-flash',
  reasoningEnabled: true,
  reasoningEffort: 'high',
  maxOutputTokens: 8192,
  workspaceId: 'w1',
  mode: 'execute' as const,
};

describe('agent api', () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it('订阅时带上 sessionId 与 Channel，并把事件交给回调', async () => {
    invokeMock.mockImplementation(
      async (_command: string, args: { channel: InstanceType<typeof ChannelMock> }) => {
        args.channel.onmessage({
          kind: 'textDelta',
          seq: 1,
          sessionId: 's1',
          agentId: 'main',
          parentAgentId: null,
          turnId: 1,
          text: '你好',
        });
      },
    );
    const onEvent = vi.fn();
    await subscribeAgent('s1', onEvent);
    expect(invokeMock).toHaveBeenCalledWith(
      'agent_subscribe',
      expect.objectContaining({ sessionId: 's1' }),
    );
    expect(onEvent).toHaveBeenCalledWith(
      expect.objectContaining({ kind: 'textDelta', text: '你好' }),
    );
  });

  it('启动成功时返回后端分配的轮次', async () => {
    invokeMock.mockResolvedValue({ turnId: 3 });
    await expect(startAgent(startRequest)).resolves.toEqual({ turnId: 3 });
    expect(invokeMock).toHaveBeenCalledWith('agent_start', {
      request: expect.objectContaining({ sessionId: 's1', input: '在吗' }),
    });
  });

  it('启动失败时归一为 IpcError', async () => {
    invokeMock.mockRejectedValue({ code: 'secret', message: '凭据错误: 未配置 API 密钥' });
    const error = await startAgent({
      ...startRequest,
      reasoningEnabled: false,
      reasoningEffort: null,
      maxOutputTokens: null,
    }).catch((item: unknown) => item);
    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({ code: 'secret' });
  });

  it('非结构化失败时错误码为 null', async () => {
    invokeMock.mockRejectedValue('channel closed');
    const error = await startAgent({
      ...startRequest,
      reasoningEnabled: false,
      reasoningEffort: null,
      maxOutputTokens: null,
    }).catch((item: unknown) => item);
    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({ code: null, message: 'channel closed' });
  });

  it('取消命令带上 sessionId 与 turnId', async () => {
    invokeMock.mockResolvedValue(undefined);
    await cancelAgent('s1', 1);
    expect(invokeMock).toHaveBeenCalledWith('agent_cancel', { sessionId: 's1', turnId: 1 });
  });

  it('读取内存会话世代号', async () => {
    invokeMock.mockResolvedValue(3);
    await expect(getAgentStoreGeneration()).resolves.toBe(3);
    expect(invokeMock).toHaveBeenCalledWith('agent_store_generation', undefined);
  });

  it('运行模式随 request 一起传给后端', async () => {
    invokeMock.mockResolvedValue({ turnId: 1 });
    await startAgent({
      ...startRequest,
      input: '先做计划',
      reasoningEnabled: false,
      reasoningEffort: null,
      maxOutputTokens: null,
      mode: 'plan',
    });
    expect(invokeMock).toHaveBeenCalledWith('agent_start', {
      request: expect.objectContaining({ mode: 'plan', model: 'deepseek-flash' }),
    });
  });

  it('读取计划并执行计划', async () => {
    invokeMock
      .mockResolvedValueOnce({ plan: { id: 'p1', title: '计划' }, body: '正文' })
      .mockResolvedValueOnce({ turnId: 2 });
    await expect(getAgentPlan('s1', 'p1')).resolves.toEqual({
      plan: { id: 'p1', title: '计划' },
      body: '正文',
    });
    expect(invokeMock).toHaveBeenLastCalledWith('agent_get_plan', {
      sessionId: 's1',
      planId: 'p1',
    });
    await expect(
      executeAgentPlan({
        sessionId: 's1',
        planId: 'p1',
        providerId: 'deepseek',
        model: 'deepseek-flash',
        reasoningEnabled: false,
        reasoningEffort: null,
        maxOutputTokens: null,
      }),
    ).resolves.toEqual({ turnId: 2 });
    expect(invokeMock).toHaveBeenLastCalledWith(
      'agent_execute_plan',
      expect.objectContaining({ request: expect.objectContaining({ planId: 'p1' }) }),
    );
  });

  it('插话返回处理结果与轮次', async () => {
    invokeMock.mockResolvedValue({ outcome: 'queued', turnId: 1 });
    const result = await steerAgent({
      sessionId: 's1',
      steerId: 'st1',
      turnId: 1,
      input: '补充',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      reasoningEnabled: false,
      reasoningEffort: null,
      maxOutputTokens: null,
      workspaceId: 'w1',
      mode: 'execute',
    });
    expect(result).toEqual({ outcome: 'queued', turnId: 1 });
    expect(invokeMock).toHaveBeenCalledWith(
      'agent_steer',
      expect.objectContaining({
        request: expect.objectContaining({ steerId: 'st1', input: '补充' }),
      }),
    );
  });

  it('插话失败时归一为 IpcError', async () => {
    invokeMock.mockRejectedValue({ code: 'invalid_argument', message: '工作区不可用' });
    const error = await steerAgent({
      sessionId: 's1',
      steerId: 'st1',
      turnId: 2,
      input: '补充',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      reasoningEnabled: false,
      reasoningEffort: null,
      maxOutputTokens: null,
      workspaceId: 'w1',
      mode: 'execute',
    }).catch((item: unknown) => item);
    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({ code: 'invalid_argument', message: '工作区不可用' });
  });
});

describe('workspace api', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockResolvedValue(undefined);
  });

  it('调用工作区的列出、添加、归档、删除和重新指定路径命令', async () => {
    await listWorkspaces();
    expect(invokeMock).toHaveBeenCalledWith('workspace_list', undefined);

    await addWorkspace('D:\\work\\project');
    expect(invokeMock).toHaveBeenCalledWith('workspace_add', { rootPath: 'D:\\work\\project' });

    await archiveWorkspace('w1');
    expect(invokeMock).toHaveBeenCalledWith('workspace_archive', { id: 'w1' });

    await removeWorkspace('w1');
    expect(invokeMock).toHaveBeenCalledWith('workspace_remove', { id: 'w1' });

    await relocateWorkspace('w1', 'D:\\work\\moved');
    expect(invokeMock).toHaveBeenCalledWith('workspace_relocate', {
      id: 'w1',
      rootPath: 'D:\\work\\moved',
    });

    invokeMock.mockResolvedValue('main');
    await expect(getWorkspaceGitBranch('w1')).resolves.toBe('main');
    expect(invokeMock).toHaveBeenCalledWith('workspace_git_branch', { id: 'w1' });
  });
});
