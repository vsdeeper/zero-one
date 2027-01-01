import { describe, expect, it } from 'vitest';
import { formatTurnTitle } from './utils';

describe('TurnFold utils', () => {
  it('本轮标题区分进行中与结束后的总用时', () => {
    expect(formatTurnTitle(0, null, 8000)).toBe('工作中 8秒');
    expect(formatTurnTitle(0, 8000, 9000)).toBe('已完成 8秒');
  });

  it('中断轮次标题仍带用时', () => {
    expect(formatTurnTitle(0, 0, 9000, true)).toBe('已中断 0毫秒');
    expect(formatTurnTitle(1000, 4000, 9000, true)).toBe('已中断 3秒');
  });
});
