import { describe, expect, it } from 'vitest';
import { formatDateTime } from '@/utils/datetime';
import { formatSnapshotTime, parseSnapshotTime } from './utils';

describe('parseSnapshotTime', () => {
  it('按文件名中的时区偏移解析绝对时间', () => {
    expect(parseSnapshotTime('app-20261210-230530+0800-2.db')).toEqual(
      new Date(Date.UTC(2026, 11, 10, 15, 5, 30)),
    );
  });

  it('旧格式和无法识别的名称返回 null', () => {
    expect(parseSnapshotTime('app-20261210-230530.db')).toBeNull();
    expect(parseSnapshotTime('app-20261210-150530Z.db')).toBeNull();
    expect(parseSnapshotTime('app.db')).toBeNull();
  });
});

describe('formatSnapshotTime', () => {
  it('把带时区偏移的文件名时间格式化为本机时区', () => {
    const name = 'app-20261210-230530+0800.db';
    expect(formatSnapshotTime(name)).toBe(formatDateTime(parseSnapshotTime(name)!));
  });

  it('带序号的快照名附上序号', () => {
    const name = 'app-20261210-230530+0800-2.db';
    expect(formatSnapshotTime(name)).toBe(`${formatDateTime(parseSnapshotTime(name)!)} #2`);
  });

  it('无法识别的名称原样返回', () => {
    expect(formatSnapshotTime('app.db')).toBe('app.db');
    expect(formatSnapshotTime('app-20261210-230530.db')).toBe('app-20261210-230530.db');
    expect(formatSnapshotTime('backup-20261210-1452.db')).toBe('backup-20261210-1452.db');
  });
});
