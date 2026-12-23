import { describe, expect, it } from 'vitest';
import { formatTurnTitle } from './utils';

describe('TurnFold utils', () => {
  it('本轮标题区分进行中与结束后的总用时', () => {
    expect(formatTurnTitle(0, null, 8000)).toBe('工作中 用时 8秒');
    expect(formatTurnTitle(0, 8000, 9000)).toBe('已完成 用时 8秒');
  });
});
