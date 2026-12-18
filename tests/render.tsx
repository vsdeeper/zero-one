import type { ReactElement, ReactNode } from 'react';
import { render } from '@testing-library/react';
import { App } from 'antd';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';

/** 测试用 QueryClient：不重试，缓存不过期，避免失败用例被重试拖慢或缓存定时器串扰 */
export function createTestQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: { retry: false, gcTime: Infinity },
      mutations: { retry: false },
    },
  });
}

/** 与应用根一致的 Provider 包装：QueryClient + antd App（message / modal 依赖它） */
export function createWrapper(client: QueryClient = createTestQueryClient()) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={client}>
        <App>{children}</App>
      </QueryClientProvider>
    );
  };
}

/** 带 Provider 渲染；返回值额外带上 client，便于断言或预置缓存 */
export function renderWithProviders(
  ui: ReactElement,
  options: { client?: QueryClient } = {},
): ReturnType<typeof render> & { client: QueryClient } {
  const client = options.client ?? createTestQueryClient();
  const view = render(ui, { wrapper: createWrapper(client) });
  return { ...view, client };
}
