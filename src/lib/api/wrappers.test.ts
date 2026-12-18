import { beforeEach, describe, expect, it, vi } from 'vitest';

const { invokeMock, setThemeMock } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  setThemeMock: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({ setTheme: setThemeMock }),
}));

import { dbStatus } from './health';
import { createItem, deleteItem, listItems } from './items';
import { getSyncData, getSyncPreview, pullSync, pushSync, setSyncConfig } from './sync';
import { applyColorPickerPrefs, startColorPick } from './color-picker';
import {
  deleteProviderSecret,
  hasProviderSecret,
  listProviderModels,
  setProviderSecret,
} from './providers';
import { applyStartupPrefs } from './startup';
import { setTitleBarColor, setWindowTheme } from './window';

describe('类型化 api 封装', () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it('items 调用对应命令与参数', async () => {
    invokeMock.mockResolvedValue([]);
    await listItems();
    expect(invokeMock).toHaveBeenLastCalledWith('list_items', undefined);

    invokeMock.mockResolvedValue({ id: '1' });
    await createItem({ name: 'n', note: 'x' });
    expect(invokeMock).toHaveBeenLastCalledWith('create_item', { input: { name: 'n', note: 'x' } });

    invokeMock.mockResolvedValue(1);
    await deleteItem('1');
    expect(invokeMock).toHaveBeenLastCalledWith('delete_item', { id: '1' });
  });

  it('sync 调用对应命令与参数', async () => {
    invokeMock.mockResolvedValue({ remoteDataDir: '' });
    await getSyncData();
    expect(invokeMock).toHaveBeenLastCalledWith('get_sync_data', undefined);

    await setSyncConfig('D:/cloud');
    expect(invokeMock).toHaveBeenLastCalledWith('set_sync_config', { remoteDataDir: 'D:/cloud' });

    await pushSync();
    expect(invokeMock).toHaveBeenLastCalledWith('sync_push', undefined);

    await pullSync();
    expect(invokeMock).toHaveBeenLastCalledWith('sync_pull', undefined);

    await getSyncPreview();
    expect(invokeMock).toHaveBeenLastCalledWith('sync_preview', undefined);
  });

  it('health 返回数据库状态', async () => {
    invokeMock.mockResolvedValue('connected');
    await expect(dbStatus()).resolves.toBe('connected');
    expect(invokeMock).toHaveBeenLastCalledWith('db_status', undefined);
  });

  it('startup 调用对应命令与参数', async () => {
    invokeMock.mockResolvedValue(undefined);
    const prefs = { autostart: false, closeToTray: false, startInTray: true };
    await applyStartupPrefs(prefs);
    expect(invokeMock).toHaveBeenLastCalledWith('apply_startup_prefs', { prefs });
  });

  it('color-picker 调用对应命令与参数', async () => {
    invokeMock.mockResolvedValue(undefined);
    const prefs = { enabled: true, hotkey: 'CommandOrControl+Shift+C' };
    await applyColorPickerPrefs(prefs);
    expect(invokeMock).toHaveBeenLastCalledWith('apply_color_picker_prefs', { prefs });

    await startColorPick();
    expect(invokeMock).toHaveBeenLastCalledWith('start_color_pick', undefined);
  });

  it('providers 密钥调用对应命令与参数', async () => {
    invokeMock.mockResolvedValue(undefined);
    await setProviderSecret('deepseek', 'sk-x');
    expect(invokeMock).toHaveBeenLastCalledWith('set_provider_secret', {
      providerId: 'deepseek',
      secret: 'sk-x',
    });

    invokeMock.mockResolvedValue(true);
    await expect(hasProviderSecret('deepseek')).resolves.toBe(true);
    expect(invokeMock).toHaveBeenLastCalledWith('has_provider_secret', { providerId: 'deepseek' });

    invokeMock.mockResolvedValue(undefined);
    await deleteProviderSecret('deepseek');
    expect(invokeMock).toHaveBeenLastCalledWith('delete_provider_secret', {
      providerId: 'deepseek',
    });
  });

  it('providers 列模型把缺省字段归一为 null', async () => {
    const request = { providerId: 'deepseek', baseUrl: null, apiKey: 'sk-temp' };
    invokeMock.mockResolvedValue({
      models: [
        {
          id: 'deepseek-chat',
          name: 'Chat',
          contextWindow: 65536,
          maxOutputTokens: 8192,
          inputModalities: ['text'],
          effortSupportedLevels: ['high'],
          effortDefaultLevel: 'high',
        },
        { id: 'deepseek-reasoner' },
      ],
    });

    const models = await listProviderModels(request);

    expect(invokeMock).toHaveBeenLastCalledWith('list_provider_models', { request });
    expect(models).toEqual([
      {
        id: 'deepseek-chat',
        name: 'Chat',
        contextWindow: 65536,
        maxOutputTokens: 8192,
        inputModalities: ['text'],
        effortSupportedLevels: ['high'],
        effortDefaultLevel: 'high',
      },
      {
        id: 'deepseek-reasoner',
        name: undefined,
        contextWindow: null,
        maxOutputTokens: null,
        inputModalities: null,
        effortSupportedLevels: null,
        effortDefaultLevel: null,
      },
    ]);
  });

  it('window 下发标题栏配色，失败时静默', async () => {
    const colors = { caption: '#0d0d0d', text: '#ffffff' };
    invokeMock.mockResolvedValue(undefined);
    await setTitleBarColor(colors);
    expect(invokeMock).toHaveBeenLastCalledWith('set_title_bar_color', colors);

    invokeMock.mockRejectedValue('not in tauri');
    await expect(setTitleBarColor(colors)).resolves.toBeUndefined();
  });

  it('window 同步系统明暗，null 交还系统跟随，失败时静默', async () => {
    setThemeMock.mockReset();
    setThemeMock.mockResolvedValue(undefined);
    await setWindowTheme('dark');
    expect(setThemeMock).toHaveBeenLastCalledWith('dark');
    await setWindowTheme(null);
    expect(setThemeMock).toHaveBeenLastCalledWith(null);

    setThemeMock.mockRejectedValue(new Error('not in tauri'));
    await expect(setWindowTheme('light')).resolves.toBeUndefined();
  });
});
