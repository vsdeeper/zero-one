import { DesktopOutlined, MoonOutlined, SunOutlined } from '@ant-design/icons';
import type { SegmentedProps } from 'antd';
import type { ThemeMode } from '@/types/theme';

/** 明暗切换选项 */
export const THEME_OPTIONS: SegmentedProps<ThemeMode>['options'] = [
  { label: '跟随系统', value: 'system', icon: <DesktopOutlined /> },
  { label: '浅色', value: 'light', icon: <SunOutlined /> },
  { label: '深色', value: 'dark', icon: <MoonOutlined /> },
];
