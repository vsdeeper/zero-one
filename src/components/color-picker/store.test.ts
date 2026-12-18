import { beforeEach, describe, expect, it, vi } from 'vitest';

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return {
    ...actual,
    applyColorPickerPrefs: vi.fn().mockResolvedValue(undefined),
  };
});

vi.mock('@/lib/store/settings-store', () => ({
  getSetting: vi.fn(),
  setSetting: vi.fn().mockResolvedValue(undefined),
}));

import { applyColorPickerPrefs } from '@/lib/api';
import { getSetting, setSetting } from '@/lib/store/settings-store';
import {
  getHotkeysPrefs,
  getToolsPrefs,
  hydrateColorPickerPrefs,
  setHotkeysPrefs,
  setToolsPrefs,
} from './store';

describe('color-picker store', () => {
  beforeEach(() => {
    vi.mocked(getSetting).mockReset();
    vi.mocked(setSetting).mockReset().mockResolvedValue(undefined);
    vi.mocked(applyColorPickerPrefs).mockReset().mockResolvedValue(undefined);
  });

  it('hydrate 读盘并下发 apply', async () => {
    vi.mocked(getSetting)
      .mockResolvedValueOnce({ colorPicker: false })
      .mockResolvedValueOnce({ colorPicker: 'Alt+C' });

    await hydrateColorPickerPrefs();

    expect(getToolsPrefs().colorPicker).toBe(false);
    expect(getHotkeysPrefs().colorPicker).toBe('Alt+C');
    expect(applyColorPickerPrefs).toHaveBeenCalledWith({
      enabled: false,
      hotkey: 'Alt+C',
    });
  });

  it('非法结构回落默认值', async () => {
    vi.mocked(getSetting).mockResolvedValueOnce({ colorPicker: 'yes' }).mockResolvedValueOnce({});

    await hydrateColorPickerPrefs();

    expect(getToolsPrefs().colorPicker).toBe(true);
    expect(getHotkeysPrefs().colorPicker).toBe('CommandOrControl+Shift+C');
  });

  it('改快捷键失败时回滚', async () => {
    vi.mocked(getSetting)
      .mockResolvedValueOnce({ colorPicker: true })
      .mockResolvedValueOnce({ colorPicker: 'CommandOrControl+Shift+C' });
    await hydrateColorPickerPrefs();

    vi.mocked(applyColorPickerPrefs).mockRejectedValueOnce(new Error('冲突'));

    await expect(setHotkeysPrefs({ colorPicker: 'Alt+X' })).rejects.toThrow('冲突');
    expect(getHotkeysPrefs().colorPicker).toBe('CommandOrControl+Shift+C');
    expect(setSetting).toHaveBeenLastCalledWith('hotkeys', {
      colorPicker: 'CommandOrControl+Shift+C',
    });
  });

  it('改开关成功时落盘并 apply', async () => {
    vi.mocked(getSetting)
      .mockResolvedValueOnce({ colorPicker: true })
      .mockResolvedValueOnce({ colorPicker: 'CommandOrControl+Shift+C' });
    await hydrateColorPickerPrefs();
    vi.mocked(applyColorPickerPrefs).mockClear();

    await setToolsPrefs({ colorPicker: false });

    expect(getToolsPrefs().colorPicker).toBe(false);
    expect(setSetting).toHaveBeenCalledWith('tools', { colorPicker: false });
    expect(applyColorPickerPrefs).toHaveBeenCalledWith({
      enabled: false,
      hotkey: 'CommandOrControl+Shift+C',
    });
  });
});
