import { useSyncExternalStore, type ReactNode } from 'react';
import {
  getHydrated,
  getResolvedMode,
  getThemePreference,
  setThemeMode,
  subscribeThemeMode,
  toggleThemeMode,
} from './store';
import { ThemeContext, type ThemeContextValue } from './theme-context';

/** 主题状态 Provider：用 useSyncExternalStore 接管外部 store；读盘由 Providers 统一触发 */
export default function ThemeProvider({ children }: { children: ReactNode }) {
  const mode = useSyncExternalStore(subscribeThemeMode, getResolvedMode, getResolvedMode);
  const preference = useSyncExternalStore(
    subscribeThemeMode,
    getThemePreference,
    getThemePreference,
  );
  const hydrated = useSyncExternalStore(subscribeThemeMode, getHydrated, getHydrated);

  const value: ThemeContextValue = {
    mode,
    preference,
    hydrated,
    setMode: setThemeMode,
    toggle: toggleThemeMode,
  };

  return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}
