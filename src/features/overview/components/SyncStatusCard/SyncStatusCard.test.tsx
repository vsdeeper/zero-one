import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { formatDateTime } from '@/utils/datetime';
import { renderWithProviders } from '@tests/render';

const {
  getSyncData,
  getSyncPreview,
  setSyncConfig,
  pushSync,
  pullSync,
  getAgentStoreGeneration,
  openMock,
} = vi.hoisted(() => ({
  getSyncData: vi.fn(),
  getSyncPreview: vi.fn(),
  setSyncConfig: vi.fn(),
  pushSync: vi.fn(),
  pullSync: vi.fn(),
  getAgentStoreGeneration: vi.fn(),
  openMock: vi.fn(),
}));

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: openMock }));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return {
    ...actual,
    getSyncData,
    getSyncPreview,
    setSyncConfig,
    pushSync,
    pullSync,
    getAgentStoreGeneration,
  };
});

import SyncStatusCard from './SyncStatusCard';

const preview = {
  remoteDir: 'D:/cloud',
  remoteDirExists: true,
  localDbModified: 1767225600000,
  snapshots: [],
  latestSnapshot: null,
  localChanged: null,
  remoteChanged: null,
  prunableSnapshots: [],
  snapshotKeep: 3,
};

function renderCard() {
  return renderWithProviders(<SyncStatusCard />);
}

describe('SyncStatusCard', () => {
  beforeEach(() => {
    getSyncData.mockReset();
    getSyncPreview.mockReset();
    setSyncConfig.mockReset();
    pushSync.mockReset();
    pullSync.mockReset();
    getAgentStoreGeneration.mockReset();
    getAgentStoreGeneration.mockResolvedValue(0);
    openMock.mockReset();
  });

  it('目录为空时提示并禁用推送/拉取', async () => {
    getSyncData.mockResolvedValue({ remoteDataDir: '' });
    renderCard();

    expect(await screen.findByText('尚未选择云盘目录，选择后才能推送或拉取')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /推送到云盘/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /从云盘拉取/ })).toBeDisabled();
  });

  it('已配置目录时按钮可用', async () => {
    getSyncData.mockResolvedValue({
      remoteDataDir: 'D:/cloud',
      lastDirection: 'push',
      lastStatus: 'success',
      lastSyncedAt: 1767225600000,
    });
    renderCard();

    expect(await screen.findByText('D:/cloud')).toBeInTheDocument();
    expect(screen.getByText(formatDateTime(1767225600000))).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /推送到云盘/ })).toBeEnabled();
    expect(screen.getByRole('button', { name: /从云盘拉取/ })).toBeEnabled();
  });

  it('选择目录后保存路径', async () => {
    const user = userEvent.setup();
    getSyncData.mockResolvedValue({ remoteDataDir: '' });
    openMock.mockResolvedValue('D:/new-cloud');
    setSyncConfig.mockResolvedValue({ remoteDataDir: 'D:/new-cloud' });
    renderCard();

    await screen.findByText('尚未选择云盘目录，选择后才能推送或拉取');
    await user.click(screen.getByRole('button', { name: '选择目录' }));

    await waitFor(() => expect(setSyncConfig).toHaveBeenCalledWith('D:/new-cloud'));
  });

  it('确认后执行推送', async () => {
    const user = userEvent.setup();
    getSyncData.mockResolvedValue({ remoteDataDir: 'D:/cloud' });
    getSyncPreview.mockResolvedValue(preview);
    pushSync.mockResolvedValue({ remoteDataDir: 'D:/cloud' });
    renderCard();

    await screen.findByText('D:/cloud');
    await user.click(screen.getByRole('button', { name: /推送到云盘/ }));

    // 弹窗打开后页面上有两个「推送到云盘」按钮，点弹窗里的确认按钮
    const buttons = await screen.findAllByRole('button', { name: /推送到云盘/ });
    await user.click(buttons[buttons.length - 1]);

    await waitFor(() => expect(pushSync).toHaveBeenCalled());
  });

  it('运行中拉取失败时提示错误', async () => {
    const user = userEvent.setup();
    getSyncData.mockResolvedValue({ remoteDataDir: 'D:/cloud' });
    getSyncPreview.mockResolvedValue({
      ...preview,
      snapshots: ['app-20260102-100000+0800.db'],
      latestSnapshot: 'app-20260102-100000+0800.db',
    });
    pullSync.mockRejectedValue(new Error('有对话正在运行，请等待结束后再拉取'));
    renderCard();

    await screen.findByText('D:/cloud');
    await user.click(screen.getByRole('button', { name: /从云盘拉取/ }));

    const buttons = await screen.findAllByRole('button', { name: /从云盘拉取/ });
    await user.click(buttons[buttons.length - 1]);

    expect(await screen.findByText('有对话正在运行，请等待结束后再拉取')).toBeInTheDocument();
  });
});
