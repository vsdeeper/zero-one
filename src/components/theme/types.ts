import type { ReactNode } from 'react';
import type { ThemeMode } from '@/types/theme';

export type ThemeProviderProps = {
  children: ReactNode;
};

export type ThemedConfigProviderProps = {
  children: ReactNode;
};

/** settings.json 的 appearance 分组 */
export type AppearanceSettings = {
  themeMode: ThemeMode;
};
