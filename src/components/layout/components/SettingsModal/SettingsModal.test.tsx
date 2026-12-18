import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';

const { setPrefsMock, setToolsMock, setHotkeysMock } = vi.hoisted(() => ({
  setPrefsMock: vi.fn(),
  setToolsMock: vi.fn().mockResolvedValue(undefined),
  setHotkeysMock: vi.fn().mockResolvedValue(undefined),
}));

vi.mock('@/components/theme', () => ({
  useThemeMode: () => ({
    mode: 'light',
    preference: 'light',
    hydrated: true,
    setMode: vi.fn(),
    toggle: vi.fn(),
  }),
}));

vi.mock('@/components/startup', () => ({
  useStartupPrefs: () => ({
    prefs: {
      autostart: true,
      closeToTray: true,
      startInTray: false,
    },
    hydrated: true,
    setPrefs: setPrefsMock,
  }),
}));

vi.mock('@/components/color-picker', () => ({
  useColorPickerPrefs: () => ({
    tools: { colorPicker: true },
    hotkeys: { colorPicker: 'CommandOrControl+Shift+C' },
    hydrated: true,
    setTools: setToolsMock,
    setHotkeys: setHotkeysMock,
  }),
}));

const providersSettingsMock = vi.hoisted(() => ({
  settings: { items: [] as { id: string; models: unknown[] }[] },
  hydrated: true,
  setSettings: vi.fn(),
  upsertEntry: vi.fn(),
  removeEntry: vi.fn(),
}));

vi.mock('@/components/model-providers', async () => {
  const actual = await vi.importActual<typeof import('@/components/model-providers')>(
    '@/components/model-providers',
  );
  return {
    ...actual,
    useProvidersSettings: () => providersSettingsMock,
  };
});

vi.mock('@/lib/api', async () => {
  const actual = await vi.importActual<typeof import('@/lib/api')>('@/lib/api');
  return {
    ...actual,
    hasProviderSecret: vi.fn().mockResolvedValue(false),
    setProviderSecret: vi.fn(),
    deleteProviderSecret: vi.fn(),
    listProviderModels: vi.fn().mockResolvedValue([]),
  };
});

import SettingsModal from './SettingsModal';

function renderModal() {
  return renderWithProviders(<SettingsModal open onClose={vi.fn()} />);
}

describe('SettingsModal', () => {
  beforeEach(() => {
    setPrefsMock.mockReset();
    setToolsMock.mockReset().mockResolvedValue(undefined);
    setHotkeysMock.mockReset().mockResolvedValue(undefined);
  });

  it('展示侧栏与通用设置分组', () => {
    renderModal();

    expect(screen.getByText('通用设置')).toBeInTheDocument();
    expect(screen.getByText('模型')).toBeInTheDocument();
    expect(screen.getByText('外观')).toBeInTheDocument();
    expect(screen.getByText('明暗')).toBeInTheDocument();
    expect(screen.getByText('启动与关闭')).toBeInTheDocument();
    expect(screen.getByText('实用工具')).toBeInTheDocument();
    expect(screen.getByText('快捷键')).toBeInTheDocument();
    expect(screen.getAllByText('屏幕取色')).toHaveLength(2);
    expect(screen.getAllByRole('switch')).toHaveLength(4);
    expect(screen.getByDisplayValue('Ctrl+Shift+C')).toBeInTheDocument();
  });

  it('切换到模型页显示添加入口', async () => {
    const user = userEvent.setup();
    renderModal();

    await user.click(screen.getByText('模型'));
    expect(screen.getByText('添加模型供应商')).toBeInTheDocument();
    expect(screen.getByText(/填入各供应商的 API 密钥即可使用其模型/)).toBeInTheDocument();
  });

  it('点击添加后在设置内切换为编辑态', async () => {
    const user = userEvent.setup();
    renderModal();

    await user.click(screen.getByText('模型'));
    await user.click(screen.getByRole('button', { name: /添加模型供应商/ }));

    expect(screen.getByRole('heading', { name: '模型' })).toBeInTheDocument();
    expect(screen.getByText(/填入各供应商的 API 密钥即可使用其模型/)).toBeInTheDocument();
    expect(screen.getByText('提供商')).toBeInTheDocument();
    expect(screen.getByText('API 密钥')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /添加模型供应商/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /取\s*消/ }));
    expect(screen.getByRole('button', { name: /添加模型供应商/ })).toBeInTheDocument();
  });

  it('切换开机启动时写入偏好', async () => {
    const user = userEvent.setup();
    renderModal();

    await user.click(screen.getAllByRole('switch')[0]);
    expect(setPrefsMock).toHaveBeenCalledWith({
      autostart: false,
      closeToTray: true,
      startInTray: false,
    });
  });

  it('关闭屏幕取色时写入 tools', async () => {
    const user = userEvent.setup();
    renderModal();

    await user.click(screen.getAllByRole('switch')[3]);
    expect(setToolsMock).toHaveBeenCalledWith({ colorPicker: false });
  });
});
