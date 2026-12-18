import { STARTUP_PREFS_DEFAULT } from '@/constants/generated/startupPrefsDefault';
import type { StartupPrefs } from '@/lib/api';

/** 默认值以 Rust StartupPrefsDto::default 为准，由 cargo test 生成 */
export const DEFAULT_STARTUP_PREFS: StartupPrefs = STARTUP_PREFS_DEFAULT;
