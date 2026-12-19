import { useState } from 'react';
import Providers from '@/components/Providers';
import { AppLayout, DEFAULT_MENU_KEY, MENU_ITEMS, type MenuKey } from '@/components/layout';
import { AgentPage, useAgentChat } from '@/features/agent';
import { OverviewPage } from '@/features/overview';
import styles from './App.module.css';

/** 聊天运行时挂在组合根：切菜单只隐藏，不卸载、不取消任务 */
function AppShell() {
  const [activeKey, setActiveKey] = useState<MenuKey>(DEFAULT_MENU_KEY);
  const chat = useAgentChat();

  return (
    <AppLayout
      items={MENU_ITEMS}
      activeKey={activeKey}
      onSelect={setActiveKey}
      title={activeKey === 'chat' ? '新对话' : undefined}
    >
      <div className={styles.host}>
        {activeKey === 'overview' ? <OverviewPage /> : null}
        <div className={styles.pane} hidden={activeKey !== 'chat'}>
          <AgentPage chat={chat} />
        </div>
      </div>
    </AppLayout>
  );
}

export default function App() {
  return (
    <Providers>
      <AppShell />
    </Providers>
  );
}
