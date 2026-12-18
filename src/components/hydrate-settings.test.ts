import { describe, expect, it, vi } from 'vitest';

const {
  hydrateThemeModeMock,
  hydrateStartupPrefsMock,
  hydrateColorPickerPrefsMock,
  hydrateProvidersSettingsMock,
} = vi.hoisted(() => ({
  hydrateThemeModeMock: vi.fn<() => Promise<void>>(),
  hydrateStartupPrefsMock: vi.fn<() => Promise<void>>(),
  hydrateColorPickerPrefsMock: vi.fn<() => Promise<void>>(),
  hydrateProvidersSettingsMock: vi.fn<() => Promise<void>>(),
}));

vi.mock('@/components/theme', () => ({ hydrateThemeMode: hydrateThemeModeMock }));
vi.mock('@/components/startup', () => ({ hydrateStartupPrefs: hydrateStartupPrefsMock }));
vi.mock('@/components/color-picker', () => ({
  hydrateColorPickerPrefs: hydrateColorPickerPrefsMock,
}));
vi.mock('@/components/model-providers', () => ({
  hydrateProvidersSettings: hydrateProvidersSettingsMock,
}));

import { hydrateSettings } from './hydrate-settings';

describe('hydrateSettings', () => {
  it('重复触发只读盘一次（StrictMode 下 effect 会执行两次）', async () => {
    hydrateThemeModeMock.mockResolvedValue(undefined);
    hydrateStartupPrefsMock.mockResolvedValue(undefined);
    hydrateColorPickerPrefsMock.mockResolvedValue(undefined);
    hydrateProvidersSettingsMock.mockResolvedValue(undefined);

    const first = hydrateSettings();
    const second = hydrateSettings();
    await Promise.all([first, second]);

    expect(second).toBe(first);
    expect(hydrateThemeModeMock).toHaveBeenCalledTimes(1);
    expect(hydrateStartupPrefsMock).toHaveBeenCalledTimes(1);
    expect(hydrateColorPickerPrefsMock).toHaveBeenCalledTimes(1);
    expect(hydrateProvidersSettingsMock).toHaveBeenCalledTimes(1);
  });
});
