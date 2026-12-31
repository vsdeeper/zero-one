import { useMutation, useQueryClient } from '@tanstack/react-query';
import { getAgentStoreGeneration, pullSync, pushSync, setSyncConfig } from '@/lib/api';
import { agentStoreReloadQueryKey } from '@/lib/query/agent-store';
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

async function readStoreGeneration(): Promise<number | undefined> {
  try {
    return await getAgentStoreGeneration();
  } catch {
    return undefined;
  }
}

function reloadChatIfStoreReset(
  client: ReturnType<typeof useQueryClient>,
  before: number | undefined,
  after: number | undefined,
) {
  if (before != null && after != null && after !== before) {
    client.setQueryData(agentStoreReloadQueryKey, Date.now());
  }
}

/** 从云盘拉取覆盖本机：成功后重载聊天缓存；失败时仅在内存会话已作废后重载 */
export function usePullSync() {
  const client = useQueryClient();
  return useMutation({
    mutationFn: pullSync,
    onMutate: async () => ({ generation: await readStoreGeneration() }),
    onSuccess: async (data) => {
      client.setQueryData(syncDataQueryKey, data);
      client.setQueryData(agentStoreReloadQueryKey, Date.now());
      await client.invalidateQueries();
    },
    onError: async (_error, _vars, context) => {
      // 主库可能已被替换，库内容查询仍要刷新；聊天缓存只跟内存会话是否作废
      reloadChatIfStoreReset(client, context?.generation, await readStoreGeneration());
      return client.invalidateQueries();
    },
  });
}
