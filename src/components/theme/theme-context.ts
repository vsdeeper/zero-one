import { createContext, useContext } from 'react';
import type { ResolvedThemeMode, ThemeMode } from '@/types/theme';

export type ThemeContextValue = {
  /** 实际生效主题，始终 light|dark */
  mode: ResolvedThemeMode;
  /** 用户选择，含 system */
  preference: ThemeMode;
  /** 是否已从 tauri-plugin-store 完成 hydrate */
  hydrated: boolean;
  setMode: (mode: ThemeMode) => void;
  /** 三态循环：light → dark → system → light */
  toggle: () => void;
};

export const ThemeContext = createContext<ThemeContextValue | null>(null);

export function useThemeMode(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) throw new Error('useThemeMode 必须在 <ThemeProvider> 内使用');
  return ctx;
}
