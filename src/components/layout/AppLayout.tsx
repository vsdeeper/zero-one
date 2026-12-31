import { useState } from 'react';
import { Divider, Layout } from 'antd';
import AppHeader from './components/AppHeader';
import AppMenu from './components/AppMenu';
import SettingsModal from './components/SettingsModal';
import SettingsEntry from './components/SettingsEntry';
import { SIDER_WIDTH } from './constants';
import type { AppLayoutProps } from './types';
import styles from './AppLayout.module.css';

/** 应用外壳：左侧栏（菜单 / 设置）+ 右侧固定页头与可滚动内容区 */
export default function AppLayout({
  items,
  activeKey,
  onSelect,
  title,
  siderExtra,
  children,
}: AppLayoutProps) {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const activeTitle = title ?? items.find((item) => item.key === activeKey)?.label;

  return (
    <Layout className={styles.layout}>
      <Layout.Sider width={SIDER_WIDTH} trigger={null} className={styles.sider}>
        <AppMenu items={items} activeKey={activeKey} onSelect={onSelect} />
        {siderExtra}
        <div className={styles.settings}>
          <SettingsEntry onClick={() => setSettingsOpen(true)} />
        </div>
        <SettingsModal open={settingsOpen} onClose={() => setSettingsOpen(false)} />
      </Layout.Sider>
      <Layout className={styles.main}>
        <AppHeader title={activeTitle} />
        {/* 默认 Divider 带上下边距，页头分割线需要贴齐 */}
        <Divider style={{ margin: 0 }} />
        <Layout.Content className={styles.content}>{children}</Layout.Content>
      </Layout>
    </Layout>
  );
}
