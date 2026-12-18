import type { SyncPreview } from '@/lib/api';
import {
  NEW_SNAPSHOT_LABEL,
  PULL_DIVERGED_HINT,
  PULL_LOCAL_NEWER_HINT,
  PUSH_DIVERGED_HINT,
  PUSH_REMOTE_NEWER_HINT,
} from '../constants';
import { formatSnapshotTime } from '../utils';
import type { SnapshotRow, SyncChanges } from './types';

/** 上次成功同步后各侧是否有改动，由后端按同步记录判断；未知按无改动处理，避免误报 */
export function getSyncChanges(preview?: SyncPreview): SyncChanges {
  return { local: Boolean(preview?.localChanged), remote: Boolean(preview?.remoteChanged) };
}

/** 只在将被覆盖的一侧有改动时提示：推送怕盖掉云盘的改动，拉取怕盖掉本机的改动 */
export function getConflictHint(changes: SyncChanges, isPush: boolean): string | null {
  const diverged = changes.local && changes.remote;
  if (isPush && changes.remote) return diverged ? PUSH_DIVERGED_HINT : PUSH_REMOTE_NEWER_HINT;
  if (!isPush && changes.local) return diverged ? PULL_DIVERGED_HINT : PULL_LOCAL_NEWER_HINT;
  return null;
}

/**
 * 生成执行后的快照预览行（新 → 旧）：
 * 推送在顶部加一行本次新快照并标出将清理的旧快照，拉取标出将恢复的最新快照
 */
export function buildSnapshotRows(preview: SyncPreview, isPush: boolean): SnapshotRow[] {
  const rows = [...preview.snapshots].reverse().map((name): SnapshotRow => ({
    key: name,
    label: formatSnapshotTime(name),
    fileName: name,
    status: isPush
      ? preview.prunableSnapshots.includes(name)
        ? 'prune'
        : 'normal'
      : name === preview.latestSnapshot
        ? 'target'
        : 'normal',
  }));
  return isPush
    ? [{ key: 'new-snapshot', label: NEW_SNAPSHOT_LABEL, status: 'new' }, ...rows]
    : rows;
}
