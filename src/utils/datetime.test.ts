import { afterEach, describe, expect, it, vi } from 'vitest';
import { DATE_TIME_MINUTE_FORMAT } from '@/constants/datetime';
import { formatDateTime, formatRelativeTime } from './datetime';

describe('datetime utils', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('formatDateTime 默认精确到秒，可指定格式', () => {
    const value = new Date(2026, 11, 11, 9, 5, 7);
    expect(formatDateTime(value)).toBe('2026-12-11 09:05:07');
    expect(formatDateTime(value, DATE_TIME_MINUTE_FORMAT)).toBe('2026-12-11 09:05');
    expect(formatDateTime(value.getTime())).toBe('2026-12-11 09:05:07');
  });

  it('formatRelativeTime 输出中文相对时间', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 11, 12, 0, 0));
    expect(formatRelativeTime(new Date(2026, 11, 11, 11, 57, 0))).toBe('3 分钟前');
    expect(formatRelativeTime(new Date(2026, 11, 11, 11, 57, 0).getTime())).toBe('3 分钟前');
  });
});
