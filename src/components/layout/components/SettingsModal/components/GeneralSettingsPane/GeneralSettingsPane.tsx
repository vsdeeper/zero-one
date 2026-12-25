import { App, Flex, Segmented, Switch } from 'antd';
import { useColorPickerPrefs } from '@/components/color-picker';
import { useStartupPrefs } from '@/components/startup';
import { useThemeMode } from '@/components/theme';
import type { StartupPrefs } from '@/lib/api';
import { toErrorMessage } from '@/lib/api';
import HotkeyInput from './components/HotkeyInput';
import SettingsSection from './components/SettingsSection';
import { THEME_OPTIONS } from '../../constants';
import type { SettingsRow } from '../../types';

/** 通用设置：外观、启动关闭、实用工具与快捷键 */
export default function GeneralSettingsPane() {
  const { message } = App.useApp();
  const { preference, setMode } = useThemeMode();
  const { prefs, setPrefs } = useStartupPrefs();
  const { tools, hotkeys, setTools, setHotkeys } = useColorPickerPrefs();

  const patchStartup = (patch: Partial<StartupPrefs>) => {
    void setPrefs({ ...prefs, ...patch });
  };

  const appearanceRows: SettingsRow[] = [
    {
      key: 'theme',
      label: '明暗',
      tooltip: 'Windows 11 下系统标题栏底色随主题变化；Windows 10 及其他系统保持系统默认标题栏。',
      control: <Segmented value={preference} onChange={setMode} options={THEME_OPTIONS} />,
    },
  ];

  const startupRows: SettingsRow[] = [
    {
      key: 'autostart',
      label: '开机启动',
      control: (
        <Switch checked={prefs.autostart} onChange={(autostart) => patchStartup({ autostart })} />
      ),
    },
    {
      key: 'closeToTray',
      label: '关闭时最小化到托盘',
      control: (
        <Switch
          checked={prefs.closeToTray}
          onChange={(closeToTray) => patchStartup({ closeToTray })}
        />
      ),
    },
    {
      key: 'startInTray',
      label: '静默启动',
      control: (
        <Switch
          checked={prefs.startInTray}
          onChange={(startInTray) => patchStartup({ startInTray })}
        />
      ),
    },
  ];

  const toolsRows: SettingsRow[] = [
    {
      key: 'colorPicker',
      label: '屏幕取色',
      tooltip:
        '从屏幕任意位置吸取颜色并复制为十六进制色值到剪贴板。仅支持 Windows。开启后可在托盘右键使用，并注册 快捷键 中的对应项。',
      control: (
        <Switch
          checked={tools.colorPicker}
          onChange={(colorPicker) => {
            void setTools({ colorPicker }).catch((error: unknown) => {
              message.error(toErrorMessage(error));
            });
          }}
        />
      ),
    },
  ];

  const hotkeyRows: SettingsRow[] = [
    {
      key: 'colorPickerHotkey',
      label: '屏幕取色',
      tooltip: '点击输入框后按下组合键即可录制；需包含 Ctrl / Alt / Shift 等修饰键。',
      control: (
        <HotkeyInput
          value={hotkeys.colorPicker}
          disabled={!tools.colorPicker}
          onChange={(colorPicker) => {
            void setHotkeys({ colorPicker }).catch((error: unknown) => {
              message.error(toErrorMessage(error));
            });
          }}
        />
      ),
    },
  ];

  return (
    <Flex vertical gap="var(--app-margin-lg)">
      <SettingsSection title="外观" rows={appearanceRows} />
      <SettingsSection title="启动与关闭" rows={startupRows} />
      <SettingsSection title="实用工具" rows={toolsRows} />
      <SettingsSection title="快捷键" rows={hotkeyRows} />
    </Flex>
  );
}
