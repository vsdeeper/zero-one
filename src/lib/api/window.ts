import { getCurrentWindow } from '@tauri-apps/api/window';
import type { ResolvedThemeMode, TitleBarColors } from '@/types/theme';
import { call, Command } from './ipc';

/** 同步系统标题栏明暗：null 交给系统跟随，非 Tauri 环境（dev:web）静默跳过 */
export async function setWindowTheme(theme: ResolvedThemeMode | null): Promise<void> {
  try {
    await getCurrentWindow().setTheme(theme);
  } catch {
    // 浏览器预览没有 Tauri 窗口，标题栏无需同步
  }
}

/** 设置系统标题栏底色与文字色（仅 Windows 11 生效）；非 Tauri 环境静默跳过 */
export async function setTitleBarColor(colors: TitleBarColors): Promise<void> {
  try {
    await call<void>(Command.SetTitleBarColor, colors);
  } catch {
    // 浏览器预览没有 Tauri 窗口；配色只影响外观，失败不打扰用户
  }
}
