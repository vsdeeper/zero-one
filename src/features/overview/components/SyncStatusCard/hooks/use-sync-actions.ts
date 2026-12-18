import { useMutation, useQueryClient } from '@tanstack/react-query';
import { pullSync, pushSync, setSyncConfig } from '@/lib/api';
import { syncDataQueryKey } from './use-sync-data';

/** 保存云盘目录：成功后用返回值即时刷新缓存 */
export function useSaveSyncConfig() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: (remoteDataDir: string) => setSyncConfig(remoteDataDir),
    onSuccess: (data) => client.setQueryData(syncDataQueryKey, data),
  });
}

/** 推送本机数据到云盘：成功更新缓存，失败重拉以回显失败状态 */
export function usePushSync() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: pushSync,
    onSuccess: (data) => client.setQueryData(syncDataQueryKey, data),
    onError: () => client.invalidateQueries({ queryKey: syncDataQueryKey }),
  });
}

/** 从云盘拉取覆盖本机：成功后同步数据更新，并刷新其他全部查询（数据库已整体替换） */
export function usePullSync() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: pullSync,
    onSuccess: async (data) => {
      client.setQueryData(syncDataQueryKey, data);
      await client.invalidateQueries();
    },
    onError: () => client.invalidateQueries({ queryKey: syncDataQueryKey }),
  });
}
