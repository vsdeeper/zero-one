import type { ComponentType, ReactNode } from 'react';

export type AppLayoutProps = {
  items: MenuItemConfig[];
  activeKey: MenuKey;
  onSelect: (key: MenuKey) => void;
  /** 覆盖页头标题；对话页用会话名，不跟菜单文案绑死 */
  title?: string;
  /** 侧栏菜单与设置之间的插槽，M5 起放工作区列表 */
  siderExtra?: ReactNode;
  children: ReactNode;
};

/** 菜单 key，与 App.tsx 的页面映射一一对应 */
export type MenuKey = 'overview' | 'chat';

/** 侧边栏菜单项配置 */
export type MenuItemConfig = {
  key: MenuKey;
  label: string;
  Icon: ComponentType;
};
