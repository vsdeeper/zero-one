import { render, screen, waitFor, within } from '@testing-library/react';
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
    subscribeAgent: vi.fn(async () => undefined),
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
    })),
    listAgentItems: vi.fn(async () => ({ items: [], hasMore: false })),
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
import { cancelAgent, openAgentWorkspace } from '@/lib/api';
import { getSetting, setSetting } from '@/lib/store/settings-store';

describe('App', () => {
  afterEach(() => {
    vi.mocked(getSetting).mockImplementation(async (_key, fallback) => fallback);
  });

  it('默认展示工作台，点工作区后再回工作台不取消任务', async () => {
    const user = userEvent.setup();
    render(<App />);

    const header = within(await screen.findByRole('banner'));
    expect(await header.findByText('工作台')).toBeInTheDocument();

    const sider = within(screen.getByRole('complementary'));
    const workbenchItem = sider.getByText('工作台').closest('li');
    expect(workbenchItem).toHaveClass('ant-conversations-item-active');

    await user.click(await screen.findByText('聊天'));
    expect(await header.findByText('聊天')).toBeInTheDocument();
    expect(workbenchItem).not.toHaveClass('ant-conversations-item-active');
    expect(sider.getByText('聊天').closest('li')).toHaveClass('ant-conversations-item-active');
    expect(screen.queryByText('开始一段对话')).not.toBeInTheDocument();
    expect(screen.queryByText('你可以这样问')).not.toBeInTheDocument();

    await user.click(sider.getByText('工作台'));
    expect(await header.findByText('工作台')).toBeInTheDocument();
    expect(workbenchItem).toHaveClass('ant-conversations-item-active');
    expect(cancelAgent).not.toHaveBeenCalled();

    await user.click(sider.getByText('聊天'));
    expect(await header.findByText('聊天')).toBeInTheDocument();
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

    const header = within(await screen.findByRole('banner'));
    expect(await header.findByText('聊天')).toBeInTheDocument();
    const sider = within(screen.getByRole('complementary'));
    await waitFor(() =>
      expect(sider.getByText('聊天').closest('li')).toHaveClass('ant-conversations-item-active'),
    );
    expect(sider.getByText('工作台').closest('li')).not.toHaveClass(
      'ant-conversations-item-active',
    );

    await user.click(sider.getByText('工作台'));
    expect(await header.findByText('工作台')).toBeInTheDocument();
    expect(setSetting).toHaveBeenCalledWith('layout', { menu: 'overview' });
  });
});
