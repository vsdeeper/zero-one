import { describe, expect, it } from 'vitest';
import { formatSnapshotTime, parseSnapshotTime } from './utils';

describe('parseSnapshotTime', () => {
  it('按本机时区解析文件名时间，分钟精度补零秒', () => {
    expect(parseSnapshotTime('app-20261210-230530-2.db')).toEqual(
      new Date(2026, 11, 10, 23, 5, 30),
    );
    expect(parseSnapshotTime('app-20261210-2305.db')).toEqual(new Date(2026, 11, 10, 23, 5, 0));
  });

  it('无法识别的名称返回 null', () => {
    expect(parseSnapshotTime('app.db')).toBeNull();
  });
});

describe('formatSnapshotTime', () => {
  it('分钟精度的快照名按文件名时间原样展示', () => {
    expect(formatSnapshotTime('app-20261210-2305.db')).toBe('2026-12-10 23:05');
  });

  it('带秒与序号的快照名保留秒并附上序号', () => {
    expect(formatSnapshotTime('app-20261210-230530.db')).toBe('2026-12-10 23:05:30');
    expect(formatSnapshotTime('app-20261210-230530-2.db')).toBe('2026-12-10 23:05:30 #2');
  });

  it('无法识别的名称原样返回', () => {
    expect(formatSnapshotTime('app.db')).toBe('app.db');
    expect(formatSnapshotTime('backup-20261210-1452.db')).toBe('backup-20261210-1452.db');
  });
});
