import type { ColorPickerApplyDto } from './bindings/ColorPickerApplyDto';
import type { HotkeysPrefsDto } from './bindings/HotkeysPrefsDto';
import type { ToolsPrefsDto } from './bindings/ToolsPrefsDto';
import { call, Command } from './ipc';

export type ToolsPrefs = ToolsPrefsDto;
export type HotkeysPrefs = HotkeysPrefsDto;
export type ColorPickerApply = ColorPickerApplyDto;

/** 将屏幕取色开关与快捷键应用到 Rust（注册热键、重建托盘） */
export function applyColorPickerPrefs(prefs: ColorPickerApply): Promise<void> {
  return call<void>(Command.ApplyColorPickerPrefs, { prefs });
}

/** 主动开始一次屏幕取色 */
export function startColorPick(): Promise<void> {
  return call<void>(Command.StartColorPick);
}
