// 由 cargo test 生成，禁止手改
import type { StartupPrefsDto } from '@/lib/api/bindings/StartupPrefsDto';

export const STARTUP_PREFS_DEFAULT: StartupPrefsDto = {"autostart":true,"closeToTray":true,"startInTray":false};
