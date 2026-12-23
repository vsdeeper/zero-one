import { beforeEach, describe, expect, it, vi } from 'vitest';

const { getSettingMock, setSettingMock } = vi.hoisted(() => ({
  getSettingMock: vi.fn(),
  setSettingMock: vi.fn(),
}));

vi.mock('@/lib/store/settings-store', () => ({
  getSetting: getSettingMock,
  setSetting: setSettingMock,
}));

import {
  getProvidersSettings,
  hydrateProvidersSettings,
  removeProviderEntry,
  setProvidersSettings,
  upsertProviderEntry,
} from './store';

describe('providers store', () => {
  beforeEach(() => {
    getSettingMock.mockReset();
    setSettingMock.mockReset().mockResolvedValue(undefined);
  });

  it('非法结构回落空列表', async () => {
    getSettingMock.mockResolvedValue({ items: 'bad' });
    await hydrateProvidersSettings();
    expect(getProvidersSettings()).toEqual({ items: [] });
  });

  it('合法结构 hydrate 后可读', async () => {
    getSettingMock.mockResolvedValue({
      items: [{ id: 'deepseek', models: [] }],
    });
    await hydrateProvidersSettings();
    expect(getProvidersSettings().items).toEqual([{ id: 'deepseek', models: [] }]);
  });

  it('旧数据 models: null 回落为空列表', async () => {
    getSettingMock.mockResolvedValue({
      items: [{ id: 'deepseek', models: null }],
    });
    await hydrateProvidersSettings();
    expect(getProvidersSettings().items).toEqual([{ id: 'deepseek', models: [] }]);
  });

  it('缺 reasoningLevels 的模型仍可 hydrate', async () => {
    getSettingMock.mockResolvedValue({
      items: [
        {
          id: 'deepseek',
          models: [
            {
              id: 'deepseek-flash',
              displayName: 'Flash',
              contextWindow: 1048576,
              maxOutputTokens: 393216,
              inputTypes: ['text', 'image'],
              reasoningEnabled: false,
            },
          ],
        },
      ],
    });
    await hydrateProvidersSettings();
    expect(getProvidersSettings().items).toEqual([
      {
        id: 'deepseek',
        models: [
          {
            id: 'deepseek-flash',
            displayName: 'Flash',
            contextWindow: 1048576,
            maxOutputTokens: 393216,
            inputTypes: ['text', 'image'],
            reasoningEnabled: false,
            reasoningLevels: [],
          },
        ],
      },
    ]);
  });

  it('upsert 与 remove 写盘', async () => {
    getSettingMock.mockResolvedValue({ items: [] });
    await hydrateProvidersSettings();

    await upsertProviderEntry({ id: 'deepseek', models: [] });
    expect(setSettingMock).toHaveBeenCalledWith('providers', {
      items: [{ id: 'deepseek', models: [] }],
    });

    await removeProviderEntry('deepseek');
    expect(setSettingMock).toHaveBeenLastCalledWith('providers', { items: [] });
  });

  it('模块被热更新重新执行后仍保留已读取的供应商', async () => {
    getSettingMock.mockResolvedValue({
      items: [{ id: 'deepseek', models: [] }],
    });
    await hydrateProvidersSettings();

    vi.resetModules();
    const reloaded = await import('./store');

    expect(reloaded.getProvidersSettings().items).toEqual([{ id: 'deepseek', models: [] }]);
    expect(reloaded.getProvidersHydrated()).toBe(true);
  });

  it('setProvidersSettings 整组替换', async () => {
    await setProvidersSettings({
      items: [{ id: 'deepseek', models: [] }],
    });
    expect(getProvidersSettings().items).toHaveLength(1);
    expect(setSettingMock).toHaveBeenCalled();
  });
});
