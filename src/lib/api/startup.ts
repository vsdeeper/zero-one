import type { StartupPrefsDto } from './bindings/StartupPrefsDto';
import { call, Command } from './ipc';

/** 对外统一命名，类型由 ts-rs 生成 */
export type StartupPrefs = StartupPrefsDto;

/** 将启动与关闭偏好应用到 Rust（关闭行为、启动显隐、系统自启登记） */
export function applyStartupPrefs(prefs: StartupPrefs): Promise<void> {
  return call<void>(Command.ApplyStartupPrefs, { prefs });
}
