import { beforeEach, describe, expect, it, vi } from 'vitest';

const { applyStartupPrefsMock, getSettingMock, setSettingMock } = vi.hoisted(() => ({
  applyStartupPrefsMock: vi.fn<(prefs: unknown) => Promise<void>>(),
  getSettingMock: vi.fn<(key: string, fallback: unknown) => Promise<unknown>>(),
  setSettingMock: vi.fn<(key: string, value: unknown) => Promise<void>>(),
}));

vi.mock('@/lib/api', () => ({
  applyStartupPrefs: applyStartupPrefsMock,
}));

vi.mock('@/lib/store/settings-store', () => ({
  getSetting: getSettingMock,
  setSetting: setSettingMock,
}));

import { DEFAULT_STARTUP_PREFS } from './constants';
import {
  getStartupHydrated,
  getStartupPrefs,
  hydrateStartupPrefs,
  setStartupPrefs,
  subscribeStartupPrefs,
} from './store';

describe('startup store', () => {
  beforeEach(() => {
    applyStartupPrefsMock.mockReset();
    getSettingMock.mockReset();
    setSettingMock.mockReset();
    getSettingMock.mockImplementation(async (_key: string, fallback: unknown) => fallback);
    applyStartupPrefsMock.mockResolvedValue(undefined);
    setSettingMock.mockResolvedValue(undefined);
  });

  it('默认值来自 Rust 生成的绑定', () => {
    expect(DEFAULT_STARTUP_PREFS).toEqual({
      autostart: true,
      closeToTray: true,
      startInTray: false,
    });
  });

  it('hydrate 读取合法偏好并同步 Rust', async () => {
    const stored = { autostart: false, closeToTray: false, startInTray: true };
    getSettingMock.mockResolvedValueOnce(stored);

    const listener = vi.fn();
    const unsubscribe = subscribeStartupPrefs(listener);

    await hydrateStartupPrefs();

    expect(getSettingMock).toHaveBeenCalledWith('startup', DEFAULT_STARTUP_PREFS);
    expect(getStartupHydrated()).toBe(true);
    expect(getStartupPrefs()).toEqual(stored);
    expect(applyStartupPrefsMock).toHaveBeenCalledWith(stored);
    expect(listener).toHaveBeenCalled();
    unsubscribe();
  });

  it('hydrate 遇到非法值时回退默认', async () => {
    getSettingMock.mockResolvedValueOnce({ closeToTray: 'yes' });

    await hydrateStartupPrefs();

    expect(getStartupPrefs()).toEqual(DEFAULT_STARTUP_PREFS);
    expect(applyStartupPrefsMock).toHaveBeenCalledWith(DEFAULT_STARTUP_PREFS);
  });

  it('setStartupPrefs 落盘并通知 Rust', async () => {
    await hydrateStartupPrefs();
    const next = { autostart: false, closeToTray: false, startInTray: true };

    await setStartupPrefs(next);

    expect(getStartupPrefs()).toEqual(next);
    expect(setSettingMock).toHaveBeenCalledWith('startup', next);
    expect(applyStartupPrefsMock).toHaveBeenCalledWith(next);
  });
});
