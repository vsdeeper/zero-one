import { useQuery } from '@tanstack/react-query';
import { getSyncData } from '@/lib/api';

/** 缓存键集中定义，失效时只改一处 */
export const syncDataQueryKey = ['sync-data'] as const;

/** 读取同步数据：云盘目录 + 最近同步状态 */
export function useSyncData() {
  return useQuery({
    queryKey: syncDataQueryKey,
    queryFn: getSyncData,
  });
}
