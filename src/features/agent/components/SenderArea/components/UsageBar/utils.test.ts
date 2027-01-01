import { describe, expect, it } from 'vitest';
import type { AgentUsageDto } from '@/lib/api';
import {
  formatApproxTokens,
  formatTokenAmount,
  formatTokens,
  occupancyPercent,
  occupancyRatio,
} from './utils';

const usage: AgentUsageDto = {
  inputTokens: 19800,
  contextWindow: 1_000_000,
  occupancy: null,
  totals: {
    inputTokens: 19800,
    outputTokens: 200,
    cacheHitTokens: 10,
    cacheMissTokens: 90,
  },
};

describe('UsageBar utils', () => {
  it('token 数按 K/M 缩短，占用值加 ~', () => {
    expect(formatTokens(416)).toBe('416');
    expect(formatTokens(5300)).toBe('5.3K');
    expect(formatTokens(1_000_000)).toBe('1.0M');
    expect(formatApproxTokens(5300)).toBe('~5.3K');
    expect(formatApproxTokens(416)).toBe('~416 tok');
  });

  it('累计用量带千分位和 tok', () => {
    expect(formatTokenAmount(9593068)).toBe('9,593,068 tok');
  });

  it('占用百分比按窗口计算', () => {
    expect(occupancyRatio(usage)).toBeCloseTo(1.98);
    expect(occupancyPercent(usage)).toBe('2%');
  });
});
