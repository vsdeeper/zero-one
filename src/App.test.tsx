import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return {
    ...actual,
    getSyncData: vi.fn(async () => ({ remoteDataDir: '' })),
    getSyncPreview: vi.fn(async () => ({
      remoteDir: '',
      remoteDirExists: false,
      localDbModified: null,
      snapshots: [],
      latestSnapshot: null,
      localChanged: null,
      remoteChanged: null,
      prunableSnapshots: [],
      snapshotKeep: 3,
    })),
    applyStartupPrefs: vi.fn(async () => undefined),
    subscribeAgent: vi.fn(async () => 0),
    startAgent: vi.fn(async () => ({ turnId: 1 })),
    cancelAgent: vi.fn(async () => undefined),
    listWorkspaces: vi.fn(async () => [
      {
        id: 'chat',
        name: '聊天',
        rootPath: 'C:\\app\\workspaces\\chat',
        kind: 'chat',
        available: true,
        createdAt: 1,
        lastOpenedAt: 1,
      },
    ]),
    getAgentSession: vi.fn(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: null,
      model: null,
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    })),
    openAgentWorkspace: vi.fn(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: null,
      model: null,
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    })),
    listAgentItems: vi.fn(async () => ({
      items: [],
      hasMore: false,
      historySeq: 0,
      activeTurn: null,
      queuedSteers: [],
    })),
    getAgentUsage: vi.fn(async () => ({
      inputTokens: null,
      contextWindow: null,
      occupancy: null,
      totals: {
        inputTokens: 0,
        outputTokens: 0,
        cacheHitTokens: null,
        cacheMissTokens: null,
      },
    })),
    getWorkspaceGitBranch: vi.fn(async () => null),
  };
});

import App from './App';
import {
  cancelAgent,
  getAgentSession,
  listAgentItems,
  listWorkspaces,
  openAgentWorkspace,
  subscribeAgent,
  type AgentEventDto,
} from '@/lib/api';
import { getSetting, setSetting } from '@/lib/store/settings-store';

async function findHeaderText(text: string) {
  await waitFor(() => {
    expect(within(screen.getByRole('banner')).getByText(text)).toBeInTheDocument();
  });
  return within(screen.getByRole('banner')).getByText(text);
}

function headerHas(text: string) {
  return within(screen.getByRole('banner')).getByText(text);
}

describe('App', () => {
  afterEach(() => {
    vi.mocked(getSetting).mockImplementation(async (_key, fallback) => fallback);
    vi.mocked(subscribeAgent).mockImplementation(async () => 0);
    vi.mocked(openAgentWorkspace).mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: null,
      model: null,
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
    vi.mocked(getAgentSession).mockImplementation(async (workspaceId: string) =>
      openAgentWorkspace(workspaceId),
    );
    vi.mocked(getAgentSession).mockImplementation(async (workspaceId: string) =>
      openAgentWorkspace(workspaceId),
    );
    vi.mocked(listWorkspaces).mockResolvedValue([
      {
        id: 'chat',
        name: '聊天',
        rootPath: 'C:\\app\\workspaces\\chat',
        kind: 'chat',
        available: true,
        createdAt: 1,
        lastOpenedAt: 1,
      },
    ]);
    vi.mocked(listAgentItems).mockResolvedValue({
      items: [],
      hasMore: false,
      historySeq: 0,
      activeTurn: null,
      queuedSteers: [],
    });
  });

  it('默认展示工作台，点工作区后再回工作台不取消任务', async () => {
    const user = userEvent.setup();
    render(<App />);

    expect(await findHeaderText('工作台')).toBeInTheDocument();

    const sider = within(screen.getByRole('complementary'));
    const workbenchItem = sider.getByText('工作台').closest('li');
    expect(workbenchItem).toHaveClass('ant-conversations-item-active');

    await user.click(await screen.findByText('聊天'));
    expect(await findHeaderText('聊天')).toBeInTheDocument();
    expect(workbenchItem).not.toHaveClass('ant-conversations-item-active');
    expect(sider.getByText('聊天').closest('li')).toHaveClass('ant-conversations-item-active');
    expect(screen.queryByText('开始一段对话')).not.toBeInTheDocument();
    expect(screen.queryByText('你可以这样问')).not.toBeInTheDocument();

    await user.click(sider.getByText('工作台'));
    expect(await findHeaderText('工作台')).toBeInTheDocument();
    expect(workbenchItem).toHaveClass('ant-conversations-item-active');
    expect(cancelAgent).not.toHaveBeenCalled();

    await user.click(sider.getByText('聊天'));
    expect(await findHeaderText('聊天')).toBeInTheDocument();
    expect(workbenchItem).not.toHaveClass('ant-conversations-item-active');
  });

  it('启动时按打开接口恢复上次工作区', async () => {
    render(<App />);
    await waitFor(() => expect(openAgentWorkspace).toHaveBeenCalledWith(undefined));
  });

  it('重启后恢复上次选中的对话，并写回侧栏选择', async () => {
    const user = userEvent.setup();
    vi.mocked(getSetting).mockImplementation(async (key, fallback) => {
      if (key === 'layout') return { menu: 'chat' };
      return fallback;
    });
    render(<App />);

    expect(await findHeaderText('聊天')).toBeInTheDocument();
    const sider = within(screen.getByRole('complementary'));
    await waitFor(() =>
      expect(sider.getByText('聊天').closest('li')).toHaveClass('ant-conversations-item-active'),
    );
    expect(sider.getByText('工作台').closest('li')).not.toHaveClass(
      'ant-conversations-item-active',
    );

    await user.click(sider.getByText('工作台'));
    expect(await findHeaderText('工作台')).toBeInTheDocument();
    expect(setSetting).toHaveBeenCalledWith('layout', { menu: 'overview' });
  });

  it('会话已有标题时页头显示该标题', async () => {
    const user = userEvent.setup();
    vi.mocked(openAgentWorkspace).mockImplementation(async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: null,
      model: null,
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: '整理同步预览',
    }));
    render(<App />);
    await user.click(await screen.findByText('聊天'));
    expect(await findHeaderText('整理同步预览')).toBeInTheDocument();
  });

  it('收到标题更新后页头换成该标题', async () => {
    const user = userEvent.setup();
    let emitEvent: ((event: AgentEventDto) => void) | undefined;
    vi.mocked(subscribeAgent).mockImplementation(async (_sessionId, onEvent) => {
      emitEvent = onEvent;
      return 0;
    });
    render(<App />);
    await user.click(await screen.findByText('聊天'));
    expect(await findHeaderText('聊天')).toBeInTheDocument();
    await waitFor(() => expect(emitEvent).toBeDefined());
    act(() => {
      emitEvent?.({
        seq: 1,
        kind: 'titleUpdated',
        sessionId: 's1',
        agentId: 'main',
        parentAgentId: null,
        title: '整理同步预览',
      });
    });
    expect(await findHeaderText('整理同步预览')).toBeInTheDocument();
  });

  it('切换工作区完成前仍显示上一份标题和消息', async () => {
    const user = userEvent.setup();
    vi.mocked(listWorkspaces).mockResolvedValue([
      {
        id: 'chat',
        name: '聊天',
        rootPath: 'C:\\app\\workspaces\\chat',
        kind: 'chat',
        available: true,
        createdAt: 1,
        lastOpenedAt: 1,
      },
      {
        id: 'other',
        name: '另一工作区',
        rootPath: 'C:\\app\\workspaces\\other',
        kind: 'user',
        available: true,
        createdAt: 2,
        lastOpenedAt: 2,
      },
    ]);
    vi.mocked(openAgentWorkspace).mockImplementation(async (workspaceId?: string) => ({
      id: workspaceId === 'other' ? 's-other' : 's1',
      workspaceId: workspaceId || 'chat',
      providerId: null,
      model: null,
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: workspaceId === 'other' ? '另一会话' : '聊天标题',
    }));
    vi.mocked(listAgentItems).mockImplementation(async (sessionId: string) => ({
      items:
        sessionId === 's-other'
          ? [
              {
                seq: 1,
                turnId: 1,
                kind: 'user',
                text: '另一条消息',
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
            ]
          : [
              {
                seq: 1,
                turnId: 1,
                kind: 'user',
                text: '聊天消息',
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
    }));
    render(<App />);
    await user.click(await screen.findByText('聊天'));
    expect(await findHeaderText('聊天标题')).toBeInTheDocument();
    expect(await screen.findByText('聊天消息')).toBeInTheDocument();

    let release: (() => void) | undefined;
    vi.mocked(openAgentWorkspace).mockImplementation(
      (workspaceId?: string) =>
        new Promise((resolve) => {
          release = () =>
            resolve({
              id: workspaceId === 'other' ? 's-other' : 's1',
              workspaceId: workspaceId || 'chat',
              providerId: null,
              model: null,
              mode: 'execute',
              reasoningEnabled: true,
              reasoningEffort: 'high',
              currentPlan: null,
              activeTurn: null,
              lastTurn: 0,
              pendingApproval: null,
              pendingQuestion: null,
              title: workspaceId === 'other' ? '另一会话' : '聊天标题',
            });
        }),
    );
    vi.mocked(getAgentSession).mockImplementation(async (workspaceId: string) => ({
      id: workspaceId === 'other' ? 's-other' : 's1',
      workspaceId: workspaceId || 'chat',
      providerId: null,
      model: null,
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: workspaceId === 'other' ? '另一会话' : '聊天标题',
    }));
    vi.mocked(getAgentSession).mockImplementation(async (workspaceId: string) => ({
      id: workspaceId === 'other' ? 's-other' : 's1',
      workspaceId: workspaceId || 'chat',
      providerId: null,
      model: null,
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: workspaceId === 'other' ? '另一会话' : '聊天标题',
    }));
    await user.click(await screen.findByText('另一工作区'));
    expect(headerHas('聊天标题')).toBeInTheDocument();
    expect(screen.getByText('聊天消息')).toBeInTheDocument();
    expect(screen.queryByText('另一条消息')).not.toBeInTheDocument();
    await act(async () => {
      release?.();
    });
    expect(await findHeaderText('另一会话')).toBeInTheDocument();
    expect(await screen.findByText('另一条消息')).toBeInTheDocument();
  });

  it('打开失败后页头和侧栏回到当前会话', async () => {
    const user = userEvent.setup();
    vi.mocked(listWorkspaces).mockResolvedValue([
      {
        id: 'chat',
        name: '聊天',
        rootPath: 'C:\\app\\workspaces\\chat',
        kind: 'chat',
        available: true,
        createdAt: 1,
        lastOpenedAt: 1,
      },
      {
        id: 'other',
        name: '另一工作区',
        rootPath: 'C:\\app\\workspaces\\other',
        kind: 'user',
        available: true,
        createdAt: 2,
        lastOpenedAt: 2,
      },
    ]);
    vi.mocked(openAgentWorkspace).mockImplementation(async (workspaceId?: string) => ({
      id: workspaceId === 'other' ? 's-other' : 's1',
      workspaceId: workspaceId || 'chat',
      providerId: null,
      model: null,
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: workspaceId === 'other' ? '另一会话' : '聊天标题',
    }));
    render(<App />);
    await user.click(await screen.findByText('聊天'));
    expect(await findHeaderText('聊天标题')).toBeInTheDocument();

    vi.mocked(openAgentWorkspace).mockRejectedValueOnce(new Error('工作区不可用'));
    await user.click(await screen.findByText('另一工作区'));
    expect(await findHeaderText('聊天标题')).toBeInTheDocument();
    const sider = within(screen.getByRole('complementary'));
    await waitFor(() =>
      expect(sider.getByText('聊天').closest('li')).toHaveClass('ant-conversations-item-active'),
    );
    expect(sider.getByText('另一工作区').closest('li')).not.toHaveClass(
      'ant-conversations-item-active',
    );
  });
});
