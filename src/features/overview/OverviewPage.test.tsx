import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return {
    ...actual,
    getSyncData: vi.fn(async () => ({ remoteDataDir: '', schemaVersion: null })),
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
  };
});

import OverviewPage from './OverviewPage';
import { WELCOME_TEXT } from './constants';

function renderPage() {
  return renderWithProviders(<OverviewPage />);
}

describe('OverviewPage', () => {
  it('渲染欢迎语、特性卡片与同步卡片', async () => {
    renderPage();

    expect(screen.getByText(WELCOME_TEXT)).toBeInTheDocument();
    expect(screen.getByText('Rust 后端')).toBeInTheDocument();
    expect(await screen.findByText('数据同步')).toBeInTheDocument();
  });

  it('未配置云盘目录时提示先选择目录', async () => {
    renderPage();

    expect(await screen.findByText('尚未选择云盘目录，选择后才能推送或拉取')).toBeInTheDocument();
  });
});
