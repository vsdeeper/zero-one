import { useState, type ReactNode } from 'react';
import { Layout } from 'antd';
import AppBrand from './components/AppBrand';
import AppHeader from './components/AppHeader';
import AppMenu from './components/AppMenu';
import SettingsModal from './components/SettingsModal';
import SettingsEntry from './components/SettingsEntry';
import { SIDER_WIDTH } from './constants';
import type { MenuItemConfig, MenuKey } from './types';
import styles from './AppLayout.module.css';

export type AppLayoutProps = {
  items: MenuItemConfig[];
  activeKey: MenuKey;
  onSelect: (key: MenuKey) => void;
  /** 覆盖页头标题；对话页用会话名，不跟菜单文案绑死 */
  title?: string;
  children: ReactNode;
};

/** 应用外壳：左侧栏（品牌 / 菜单 / 设置）+ 右侧固定页头与可滚动内容区 */
export default function AppLayout({ items, activeKey, onSelect, title, children }: AppLayoutProps) {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const activeTitle = title ?? items.find((item) => item.key === activeKey)?.label;

  return (
    <Layout className={styles.layout}>
      <Layout.Sider width={SIDER_WIDTH} trigger={null} className={styles.sider}>
        <AppBrand />
        <AppMenu items={items} activeKey={activeKey} onSelect={onSelect} />
        <div className={styles.settings}>
          <SettingsEntry onClick={() => setSettingsOpen(true)} />
        </div>
        <SettingsModal open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      </Layout.Sider>
      <Layout className={styles.main}>
        <AppHeader title={activeTitle} />
        <Layout.Content className={styles.content}>{children}</Layout.Content>
      </Layout>
    </Layout>
  );
}
