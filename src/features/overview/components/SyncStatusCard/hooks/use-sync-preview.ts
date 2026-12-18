import { useQuery } from '@tanstack/react-query';
import { getSyncPreview } from '@/lib/api';

/** 缓存键集中定义，失效时只改一处 */
export const syncPreviewQueryKey = ['sync-preview'] as const;

/** 读取同步预览；enabled 控制弹窗打开时才拉取，保证信息实时 */
export function useSyncPreview(enabled: boolean) {
  return useQuery({
    queryKey: syncPreviewQueryKey,
    queryFn: getSyncPreview,
    enabled,
  });
}
