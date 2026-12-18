import { QueryClient } from '@tanstack/react-query';

/** 构建全局 QueryClient：统一默认重试与缓存策略 */
export function createQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        staleTime: 30_000,
        retry: 1,
        refetchOnWindowFocus: false,
      },
    },
  });
}
