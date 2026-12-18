import { describe, expect, it } from 'vitest';
import { createQueryClient } from './query-client';

describe('createQueryClient', () => {
  it('应用统一的默认缓存与重试策略', () => {
    const client = createQueryClient();
    const queries = client.getDefaultOptions().queries;

    expect(queries?.staleTime).toBe(30_000);
    expect(queries?.retry).toBe(1);
    expect(queries?.refetchOnWindowFocus).toBe(false);
  });
});
