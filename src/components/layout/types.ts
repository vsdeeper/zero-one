import type { ComponentType } from 'react';

/** 菜单 key，与 App.tsx 的页面映射一一对应 */
export type MenuKey = 'overview' | 'items';

/** 侧边栏菜单项配置 */
export type MenuItemConfig = {
  key: MenuKey;
  label: string;
  Icon: ComponentType;
};
