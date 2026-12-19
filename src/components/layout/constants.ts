import { DashboardOutlined, MessageOutlined } from '@ant-design/icons';
import type { MenuItemConfig, MenuKey } from './types';

/** 侧边栏宽度 */
export const SIDER_WIDTH = 232;

/** 设置弹窗宽度（左右分栏） */
export const SETTINGS_MODAL_WIDTH = 800;

/** 设置弹窗侧栏宽度 */
export const SETTINGS_NAV_WIDTH = 160;

/** 默认选中菜单 */
export const DEFAULT_MENU_KEY: MenuKey = 'overview';

/** 侧边栏菜单；聊天页由 App 保活挂载，不走按菜单卸载的页面映射 */
export const MENU_ITEMS: MenuItemConfig[] = [
  { key: 'overview', label: '工作台', Icon: DashboardOutlined },
  { key: 'chat', label: '对话', Icon: MessageOutlined },
];
