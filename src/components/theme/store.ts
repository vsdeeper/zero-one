import { setTitleBarColor, setWindowTheme } from '@/lib/api';
import { titleBarColors } from '@/lib/design-tokens';
import { SETTINGS_KEYS } from '@/lib/store/keys';
import { getSetting, patchSetting } from '@/lib/store/settings-store';
import type { ResolvedThemeMode, ThemeMode } from '@/types/theme';
import { DEFAULT_THEME_PREFERENCE, THEME_MODE_CYCLE } from './constants';
import type { AppearanceSettings } from './types';
import { applyThemeToDom, resolveMode } from './utils';

/**
 * 主题外部 store（配合 useSyncExternalStore）。
 * - preference：用户选择（light|dark|system），持久化到 settings.json 的 appearance.themeMode；
 * - resolvedMode：实际生效主题（始终 light|dark），写入 html[data-theme]；
 * - 初始按 system 解析，首帧即与系统一致，hydrate 后再用保存的偏好覆盖。
 */
let currentPreference: ThemeMode = 'system';
let resolvedMode: ResolvedThemeMode = resolveMode('system');
let systemMql: MediaQueryList | null = null;
let hydrated = false;
const listeners = new Set<() => void>();

function notify(): void {
  listeners.forEach((listener) => listener());
}

/** 系统明暗变化回调（模块级稳定函数，避免 removeEventListener 失配） */
function handleSystemThemeChange(): void {
  if (currentPreference !== 'system') return;
  const next = resolveMode('system');
  if (next === resolvedMode) return;
  resolvedMode = next;
  applyThemeToDom('system');
  syncTitleBarColor();
  notify();
}

/** 标题栏底色按实际生效主题取色；system 下系统明暗变化时也要重新下发 */
function syncTitleBarColor(): void {
  void setTitleBarColor(titleBarColors[resolvedMode]);
}

/**
 * 系统标题栏随偏好切换：明暗交给 setTheme（system 传 null 由 Tauri 跟随系统，Windows 10 也生效），
 * 底色在 Windows 11 上再覆盖为主题色；须在 resolvedMode 更新后调用
 */
function syncWindowTheme(pref: ThemeMode): void {
  void setWindowTheme(pref === 'system' ? null : pref);
  syncTitleBarColor();
}

/** 幂等同步 matchMedia 监听：进入 system 挂载，离开移除 */
function syncMediaQueryListener(pref: ThemeMode): void {
  if (pref === 'system') {
    if (systemMql === null) {
      systemMql = window.matchMedia('(prefers-color-scheme: dark)');
      systemMql.addEventListener('change', handleSystemThemeChange);
    }
  } else if (systemMql !== null) {
    systemMql.removeEventListener('change', handleSystemThemeChange);
    systemMql = null;
  }
}

export function getThemePreference(): ThemeMode {
  return currentPreference;
}

export function getResolvedMode(): ResolvedThemeMode {
  return resolvedMode;
}

export function getHydrated(): boolean {
  return hydrated;
}

export function subscribeThemeMode(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function setThemeMode(next: ThemeMode): void {
  if (next === currentPreference) return;
  currentPreference = next;
  syncMediaQueryListener(next);
  resolvedMode = resolveMode(next);
  applyThemeToDom(next);
  syncWindowTheme(next);
  void patchSetting<AppearanceSettings>(SETTINGS_KEYS.appearance, { themeMode: next });
  notify();
}

/** 三态循环：light → dark → system → light */
export function toggleThemeMode(): void {
  const i = THEME_MODE_CYCLE.indexOf(currentPreference);
  setThemeMode(THEME_MODE_CYCLE[(i + 1) % THEME_MODE_CYCLE.length]);
}

/** 启动时从 settings.json 的 appearance 分组读取偏好并应用，然后标记 hydrated */
export async function hydrateThemeMode(): Promise<void> {
  const appearance = await getSetting<Partial<AppearanceSettings> | null>(
    SETTINGS_KEYS.appearance,
    null,
  );
  const stored = appearance?.themeMode;
  const pref: ThemeMode =
    stored === 'light' || stored === 'dark' || stored === 'system'
      ? stored
      : DEFAULT_THEME_PREFERENCE;

  currentPreference = pref;
  syncMediaQueryListener(pref);
  resolvedMode = resolveMode(pref);
  applyThemeToDom(pref);
  syncWindowTheme(pref);
  hydrated = true;
  notify();
}
