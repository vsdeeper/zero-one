import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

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
        id: 'default',
        name: '默认工作区',
        rootPath: 'C:\\app\\workspaces\\default',
        kind: 'default',
        available: true,
        createdAt: 1,
        lastOpenedAt: 1,
      },
    ]),
    openAgentWorkspace: vi.fn(async () => ({
      id: 's1',
      workspaceId: 'default',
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
  };
});

import App from './App';
import { cancelAgent, openAgentWorkspace } from '@/lib/api';

describe('App', () => {
  it('默认展示工作台，点工作区后再回工作台不取消任务', async () => {
    const user = userEvent.setup();
    render(<App />);

    const header = within(await screen.findByRole('banner'));
    expect(await header.findByText('工作台')).toBeInTheDocument();

    await user.click(await screen.findByText('默认工作区'));
    expect(await header.findByText('默认工作区')).toBeInTheDocument();
    expect(screen.getByText('开始一段对话')).toBeInTheDocument();

    await user.click(screen.getByText('工作台'));
    expect(await header.findByText('工作台')).toBeInTheDocument();
    expect(cancelAgent).not.toHaveBeenCalled();

    await user.click(screen.getByText('默认工作区'));
    expect(await screen.findByText('开始一段对话')).toBeInTheDocument();
  });

  it('启动时按打开接口恢复上次工作区', async () => {
    render(<App />);
    await waitFor(() => expect(openAgentWorkspace).toHaveBeenCalledWith(undefined));
  });
});
