import { hydrateColorPickerPrefs } from '@/components/color-picker';
import { hydrateProvidersSettings } from '@/components/model-providers';
import { hydrateStartupPrefs } from '@/components/startup';
import { hydrateThemeMode } from '@/components/theme';

let pending: Promise<void> | null = null;

/**
 * 启动时统一读取本机设置（主题、启动偏好、实用工具与快捷键、模型供应商）。
 * StrictMode 下 effect 会执行两次，这里复用同一个 Promise，保证只读盘、只下发 Rust 一次。
 */
export function hydrateSettings(): Promise<void> {
  pending ??= Promise.all([
    hydrateThemeMode(),
    hydrateStartupPrefs(),
    hydrateColorPickerPrefs(),
    hydrateProvidersSettings(),
  ]).then(() => undefined);
  return pending;
}
