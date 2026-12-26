import { describe, expect, it } from 'vitest';
import type { SyncPreview } from '@/lib/api';
import { buildSnapshotRows, getConflictHint, getSyncChanges } from './utils';

const preview: SyncPreview = {
  remoteDir: 'D:/cloud',
  remoteDirExists: true,
  localDbModified: 1767225600000,
  snapshots: ['app-20260101-100000+0800.db', 'app-20260102-100000+0800.db'],
  latestSnapshot: 'app-20260102-100000+0800.db',
  localChanged: false,
  remoteChanged: true,
  prunableSnapshots: ['app-20260101-100000+0800.db'],
  snapshotKeep: 3,
};

describe('getSyncChanges', () => {
  it('按后端判断给出各侧改动，未知按无改动处理', () => {
    expect(getSyncChanges(preview)).toEqual({ local: false, remote: true });
    expect(getSyncChanges({ ...preview, localChanged: null, remoteChanged: null })).toEqual({
      local: false,
      remote: false,
    });
    expect(getSyncChanges(undefined)).toEqual({ local: false, remote: false });
  });
});

describe('getConflictHint', () => {
  it('只在将被覆盖的一侧有改动时提示', () => {
    expect(getConflictHint({ local: false, remote: true }, true)).toContain('其他设备推送过');
    expect(getConflictHint({ local: false, remote: true }, false)).toBeNull();
    expect(getConflictHint({ local: true, remote: false }, false)).toContain('本机数据有改动');
    expect(getConflictHint({ local: true, remote: false }, true)).toBeNull();
  });

  it('两侧都有改动时提示不会合并', () => {
    expect(getConflictHint({ local: true, remote: true }, true)).toContain('都有改动');
    expect(getConflictHint({ local: true, remote: true }, false)).toContain('都有改动');
  });
});

describe('buildSnapshotRows', () => {
  it('推送：顶部加本次新快照，按新到旧排列并标出将清理', () => {
    const rows = buildSnapshotRows(preview, true);
    expect(rows.map((row) => row.status)).toEqual(['new', 'normal', 'prune']);
    expect(rows[1].fileName).toBe('app-20260102-100000+0800.db');
  });

  it('拉取：只标出将恢复的最新快照', () => {
    const rows = buildSnapshotRows(preview, false);
    expect(rows.map((row) => row.status)).toEqual(['target', 'normal']);
  });
});
