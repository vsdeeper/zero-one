import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncPreview } from '@/lib/api';
import { formatDateTime } from '@/utils/datetime';
import { parseSnapshotTime } from '../utils';
import SyncConfirmModal from './SyncConfirmModal';

const preview: SyncPreview = {
  remoteDir: 'D:/cloud',
  remoteDirExists: true,
  localDbModified: 1767225600000,
  snapshots: ['app-20260102-100000+0800.db'],
  latestSnapshot: 'app-20260102-100000+0800.db',
  localChanged: false,
  remoteChanged: true,
  prunableSnapshots: [],
  snapshotKeep: 3,
};

const REMOTE_HINT = '上次同步后其他设备推送过新快照，推送前请确认不需要先拉取';

function renderModal(direction: 'push' | 'pull', overrides: Partial<SyncPreview> = {}) {
  return render(
    <SyncConfirmModal
      open
      direction={direction}
      preview={{ ...preview, ...overrides }}
      loading={false}
      submitting={false}
      onCancel={vi.fn()}
      onConfirm={vi.fn()}
    />,
  );
}

describe('SyncConfirmModal', () => {
  it('云盘有其他设备的新快照时，推送在「较新」上给出警告', async () => {
    renderModal('push');
    await userEvent.hover(await screen.findByText('较新'));
    expect(await screen.findByText(REMOTE_HINT)).toBeInTheDocument();
  });

  it('云盘有新快照时，拉取不告警', async () => {
    renderModal('pull');
    await userEvent.hover(await screen.findByText('较新'));
    expect(screen.queryByText(REMOTE_HINT)).not.toBeInTheDocument();
  });

  it('对比本机与云盘，云盘时间取自快照文件名', async () => {
    renderModal('pull');
    expect(await screen.findByText('本机数据库')).toBeInTheDocument();
    expect(screen.getByText('云盘最新快照')).toBeInTheDocument();
    expect(
      screen.getAllByText(formatDateTime(parseSnapshotTime('app-20260102-100000+0800.db')!)).length,
    ).toBeGreaterThan(0);
  });

  it('两侧都有改动时都标「有改动」', async () => {
    renderModal('push', { localChanged: true });
    expect(await screen.findAllByText('有改动')).toHaveLength(2);
    expect(screen.queryByText('较新')).not.toBeInTheDocument();
  });

  it('两侧都无改动时不标记', async () => {
    renderModal('push', { remoteChanged: false });
    expect(await screen.findByText('本机数据库')).toBeInTheDocument();
    expect(screen.queryByText('较新')).not.toBeInTheDocument();
  });

  it('推送时快照列表预览本次新增', async () => {
    renderModal('push');
    expect(await screen.findByText('本次推送生成')).toBeInTheDocument();
    expect(screen.getByText('新增')).toBeInTheDocument();
  });

  it('拉取时标出将恢复的快照', async () => {
    renderModal('pull');
    expect(await screen.findByText('将恢复')).toBeInTheDocument();
    expect(screen.queryByText('本次推送生成')).not.toBeInTheDocument();
  });
});
