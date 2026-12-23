import { useEffect, useState } from 'react';
import { QueryClientProvider } from '@tanstack/react-query';
import { ColorPickerErrorListener } from '@/components/color-picker';
import { hydrateSettings } from '@/components/hydrate-settings';
import { ThemeProvider, ThemedConfigProvider } from '@/components/theme';
import { createQueryClient } from '@/lib/query/query-client';
import type { ProvidersProps } from './types';

/** 全局 Provider 装配：主题状态 → antd 主题/locale → 数据层 */
export default function Providers({ children }: ProvidersProps) {
  const [queryClient] = useState(createQueryClient);

  useEffect(() => {
    void hydrateSettings();
  }, []);

  return (
    <ThemeProvider>
      <ThemedConfigProvider>
        <ColorPickerErrorListener />
        <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
      </ThemedConfigProvider>
    </ThemeProvider>
  );
}
