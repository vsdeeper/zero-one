import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createTestQueryClient, createWrapper } from '@tests/render';

const { setSyncConfig, pushSync, pullSync, getAgentStoreGeneration } = vi.hoisted(() => ({
  setSyncConfig: vi.fn(),
  pushSync: vi.fn(),
  pullSync: vi.fn(),
  getAgentStoreGeneration: vi.fn(),
}));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return { ...actual, setSyncConfig, pushSync, pullSync, getAgentStoreGeneration };
});

import { agentStoreReloadQueryKey } from '@/lib/query/agent-store';
import { usePullSync, usePushSync, useSaveSyncConfig } from './use-sync-actions';
import { syncDataQueryKey } from './use-sync-data';

const syncData = { remoteDataDir: 'D:/cloud', lastStatus: 'success' };

function setup<T>(useHook: () => T) {
  const client = createTestQueryClient();
  const invalidate = vi.spyOn(client, 'invalidateQueries');
  const view = renderHook(useHook, { wrapper: createWrapper(client) });
  return { client, invalidate, ...view };
}

describe('use-sync-actions', () => {
  beforeEach(() => {
    setSyncConfig.mockReset();
    pushSync.mockReset();
    pullSync.mockReset();
    getAgentStoreGeneration.mockReset();
    getAgentStoreGeneration.mockResolvedValue(1);
  });

  describe('useSaveSyncConfig', () => {
    it('保存成功后用返回值直接写入缓存，不再重新拉取', async () => {
      setSyncConfig.mockResolvedValue(syncData);
      const { client, invalidate, result } = setup(useSaveSyncConfig);

      await act(async () => {
        await result.current.mutateAsync('D:/cloud');
      });

      expect(setSyncConfig).toHaveBeenCalledWith('D:/cloud');
      expect(client.getQueryData(syncDataQueryKey)).toEqual(syncData);
      expect(invalidate).not.toHaveBeenCalled();
    });
  });

  describe('usePushSync', () => {
    it('推送成功后更新同步数据缓存', async () => {
      pushSync.mockResolvedValue(syncData);
      const { client, invalidate, result } = setup(usePushSync);

      await act(async () => {
        await result.current.mutateAsync();
      });

      expect(client.getQueryData(syncDataQueryKey)).toEqual(syncData);
      expect(invalidate).not.toHaveBeenCalled();
    });

    it('推送失败时重拉同步数据以回显失败状态', async () => {
      pushSync.mockRejectedValue(new Error('boom'));
      const { client, invalidate, result } = setup(usePushSync);

      await act(async () => {
        await expect(result.current.mutateAsync()).rejects.toThrow('boom');
      });

      expect(invalidate).toHaveBeenCalledWith({ queryKey: syncDataQueryKey });
      expect(client.getQueryData(syncDataQueryKey)).toBeUndefined();
    });
  });

  describe('usePullSync', () => {
    it('拉取成功后写入同步数据并失效全部查询（数据库已整体替换）', async () => {
      pullSync.mockResolvedValue(syncData);
      const { client, invalidate, result } = setup(usePullSync);

      await act(async () => {
        await result.current.mutateAsync();
      });

      expect(client.getQueryData(syncDataQueryKey)).toEqual(syncData);
      // 不带过滤条件即失效所有查询
      expect(invalidate).toHaveBeenCalledWith();
      expect(client.getQueryData(agentStoreReloadQueryKey)).toEqual(expect.any(Number));
    });

    it('拉取失败时失效全部查询（主库可能已被替换）', async () => {
      pullSync.mockRejectedValue(new Error('pull failed'));
      const { client, invalidate, result } = setup(usePullSync);

      await act(async () => {
        await expect(result.current.mutateAsync()).rejects.toThrow('pull failed');
      });

      expect(invalidate).toHaveBeenCalledTimes(1);
      expect(invalidate).toHaveBeenCalledWith();
      expect(client.getQueryData(agentStoreReloadQueryKey)).toBeUndefined();
    });

    it('忙碌拒绝且内存会话未作废时不重载聊天缓存', async () => {
      pullSync.mockRejectedValue(new Error('有对话正在运行，请等待结束后再拉取'));
      const { client, result } = setup(usePullSync);

      await act(async () => {
        await expect(result.current.mutateAsync()).rejects.toThrow('有对话正在运行');
      });

      expect(getAgentStoreGeneration).toHaveBeenCalled();
      expect(client.getQueryData(agentStoreReloadQueryKey)).toBeUndefined();
    });

    it('拉取失败但内存会话已作废时重载聊天缓存', async () => {
      pullSync.mockRejectedValue(new Error('pull failed'));
      getAgentStoreGeneration.mockResolvedValueOnce(1).mockResolvedValueOnce(2);
      const { client, result } = setup(usePullSync);

      await act(async () => {
        await expect(result.current.mutateAsync()).rejects.toThrow('pull failed');
      });

      expect(client.getQueryData(agentStoreReloadQueryKey)).toEqual(expect.any(Number));
    });
  });
});
