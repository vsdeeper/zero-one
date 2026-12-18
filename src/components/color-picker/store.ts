import {
  applyColorPickerPrefs,
  toErrorMessage,
  type HotkeysPrefs,
  type ToolsPrefs,
} from '@/lib/api';
import { SETTINGS_KEYS } from '@/lib/store/keys';
import { getSetting, setSetting } from '@/lib/store/settings-store';
import { DEFAULT_HOTKEYS_PREFS, DEFAULT_TOOLS_PREFS } from './constants';

/**
 * 实用工具与快捷键外部 store。
 * 持久化走 settings.json 的 tools / hotkeys；行为生效经 apply_color_picker_prefs。
 */
let toolsPrefs: ToolsPrefs = { ...DEFAULT_TOOLS_PREFS };
let hotkeysPrefs: HotkeysPrefs = { ...DEFAULT_HOTKEYS_PREFS };
let hydrated = false;
let hydrateApplyError: string | null = null;
const listeners = new Set<() => void>();

function notify(): void {
  listeners.forEach((listener) => listener());
}

function isToolsPrefs(value: unknown): value is ToolsPrefs {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Record<string, unknown>;
  return typeof candidate.colorPicker === 'boolean';
}

function isHotkeysPrefs(value: unknown): value is HotkeysPrefs {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Record<string, unknown>;
  return typeof candidate.colorPicker === 'string' && candidate.colorPicker.length > 0;
}

async function applyCurrent(): Promise<void> {
  await applyColorPickerPrefs({
    enabled: toolsPrefs.colorPicker,
    hotkey: hotkeysPrefs.colorPicker,
  });
}

export function getToolsPrefs(): ToolsPrefs {
  return toolsPrefs;
}

export function getHotkeysPrefs(): HotkeysPrefs {
  return hotkeysPrefs;
}

export function getColorPickerHydrated(): boolean {
  return hydrated;
}

export function subscribeColorPicker(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** 更新实用工具开关并下发 Rust */
export async function setToolsPrefs(next: ToolsPrefs): Promise<void> {
  if (next.colorPicker === toolsPrefs.colorPicker) return;
  const previous = toolsPrefs;
  toolsPrefs = next;
  notify();
  await setSetting(SETTINGS_KEYS.tools, next);
  try {
    await applyCurrent();
  } catch (error) {
    toolsPrefs = previous;
    notify();
    await setSetting(SETTINGS_KEYS.tools, previous);
    throw error;
  }
}

/** 更新快捷键并下发 Rust */
export async function setHotkeysPrefs(next: HotkeysPrefs): Promise<void> {
  if (next.colorPicker === hotkeysPrefs.colorPicker) return;
  const previous = hotkeysPrefs;
  hotkeysPrefs = next;
  notify();
  await setSetting(SETTINGS_KEYS.hotkeys, next);
  try {
    await applyCurrent();
  } catch (error) {
    hotkeysPrefs = previous;
    notify();
    await setSetting(SETTINGS_KEYS.hotkeys, previous);
    throw error;
  }
}

/** 启动时从 settings.json 读取并同步给 Rust */
export async function hydrateColorPickerPrefs(): Promise<void> {
  const [storedTools, storedHotkeys] = await Promise.all([
    getSetting<unknown>(SETTINGS_KEYS.tools, DEFAULT_TOOLS_PREFS),
    getSetting<unknown>(SETTINGS_KEYS.hotkeys, DEFAULT_HOTKEYS_PREFS),
  ]);
  toolsPrefs = isToolsPrefs(storedTools) ? storedTools : DEFAULT_TOOLS_PREFS;
  hotkeysPrefs = isHotkeysPrefs(storedHotkeys) ? storedHotkeys : DEFAULT_HOTKEYS_PREFS;
  hydrated = true;
  notify();
  try {
    await applyCurrent();
    hydrateApplyError = null;
  } catch (error) {
    // 偏好已采用读盘结果；注册失败留给 UI 提示一次
    hydrateApplyError = toErrorMessage(error);
  }
}

/** 取出并清空启动时快捷键注册失败信息 */
export function consumeColorPickerHydrateError(): string | null {
  const error = hydrateApplyError;
  hydrateApplyError = null;
  return error;
}
