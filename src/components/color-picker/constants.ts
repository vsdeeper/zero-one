import { HOTKEYS_PREFS_DEFAULT } from '@/constants/generated/hotkeysPrefsDefault';
import { TOOLS_PREFS_DEFAULT } from '@/constants/generated/toolsPrefsDefault';
import type { HotkeysPrefs, ToolsPrefs } from '@/lib/api';

/** 默认值以 Rust ToolsPrefsDto::default / HotkeysPrefsDto::default 为准 */
export const DEFAULT_TOOLS_PREFS: ToolsPrefs = TOOLS_PREFS_DEFAULT;
export const DEFAULT_HOTKEYS_PREFS: HotkeysPrefs = HOTKEYS_PREFS_DEFAULT;

export const COLOR_PICKER_ERROR_EVENT = 'color-picker:error';
