import type { ResolvedThemeMode, ThemeMode } from '@/types/theme';

/** 把用户偏好解析为实际生效主题：system 交给系统明暗 */
export function resolveMode(pref: ThemeMode): ResolvedThemeMode {
  if (pref !== 'system') return pref;
  return window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light';
}

/** 把主题写进 html[data-theme]，供 CSS 与 color-scheme 使用 */
export function applyThemeToDom(pref: ThemeMode): void {
  const resolved = resolveMode(pref);
  document.documentElement.dataset.theme = resolved;
  document.documentElement.style.colorScheme = resolved;
}
