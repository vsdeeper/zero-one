import { render, screen, within } from '@testing-library/react';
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
  };
});

import App from './App';
import { cancelAgent } from '@/lib/api';

describe('App', () => {
  it('默认展示工作台，切到对话后再回工作台不取消任务', async () => {
    const user = userEvent.setup();
    render(<App />);

    const header = within(await screen.findByRole('banner'));
    expect(await header.findByText('工作台')).toBeInTheDocument();

    await user.click(screen.getByText('对话'));
    expect(await header.findByText('新对话')).toBeInTheDocument();
    expect(screen.getByText('开始一段对话')).toBeInTheDocument();

    await user.click(screen.getByText('工作台'));
    expect(await header.findByText('工作台')).toBeInTheDocument();
    expect(cancelAgent).not.toHaveBeenCalled();

    await user.click(screen.getByText('对话'));
    expect(await screen.findByText('开始一段对话')).toBeInTheDocument();
  });
});
