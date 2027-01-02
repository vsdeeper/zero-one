import type { ComponentType, ReactNode } from 'react';

export type AppLayoutProps = {
  items: MenuItemConfig[];
  activeKey: MenuKey;
  /** 覆盖页头标题；对话页用会话名，不跟菜单文案绑死 */
  title?: string;
  /** 侧栏设置上方的导航，工作台与工作区共用一套 Conversations */
  siderExtra?: ReactNode;
  /** 打开完成后的工作区；变化时重建主栏，标题和消息一起换 */
  contentKey?: string;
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
