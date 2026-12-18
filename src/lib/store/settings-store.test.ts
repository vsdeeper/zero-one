import { beforeEach, describe, expect, it, vi } from 'vitest';

const { loadMock, store } = vi.hoisted(() => {
  const store = {
    get: vi.fn(),
    set: vi.fn(),
    save: vi.fn(),
  };
  return { loadMock: vi.fn(async () => store), store };
});

vi.mock('@tauri-apps/plugin-store', () => ({ load: loadMock }));

import { getSetting, patchSetting, saveSettings, setSetting } from './settings-store';

describe('settings-store', () => {
  beforeEach(() => {
    store.get.mockReset();
    store.set.mockReset();
    store.save.mockReset();
  });

  it('缺失值返回 fallback，存在时返回原值，且只加载一次 Store', async () => {
    store.get.mockResolvedValueOnce(undefined).mockResolvedValueOnce({ themeMode: 'dark' });

    await expect(getSetting('appearance', null)).resolves.toBeNull();
    await expect(getSetting('appearance', null)).resolves.toEqual({ themeMode: 'dark' });

    // 懒加载单例：多次读取只 load 一次
    expect(loadMock).toHaveBeenCalledTimes(1);
    expect(loadMock).toHaveBeenCalledWith('settings.json', { autoSave: true });
  });

  it('写入与显式保存都走同一个 Store', async () => {
    await setSetting('appearance', { themeMode: 'dark' });
    await saveSettings();

    expect(store.set).toHaveBeenCalledWith('appearance', { themeMode: 'dark' });
    expect(store.save).toHaveBeenCalled();
  });

  it('patchSetting 保留同组其他字段', async () => {
    store.get.mockResolvedValueOnce({ themeMode: 'dark', locale: 'zh-CN' });

    await patchSetting('appearance', { themeMode: 'light' });

    expect(store.set).toHaveBeenCalledWith('appearance', { themeMode: 'light', locale: 'zh-CN' });
  });

  it('patchSetting 在分组缺失时直接写入补丁', async () => {
    store.get.mockResolvedValueOnce(undefined);

    await patchSetting('appearance', { themeMode: 'light' });

    expect(store.set).toHaveBeenCalledWith('appearance', { themeMode: 'light' });
  });
});
