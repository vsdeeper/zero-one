import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import Providers from '@/components/Providers';
import { AppLayout, DEFAULT_MENU_KEY, MENU_ITEMS, type MenuKey } from '@/components/layout';
import { WorkspaceList } from '@/components/workspace-list';
import { useWorkspaces } from '@/components/workspace-list/hooks/use-workspaces';
import { AgentPage, useAgentChat } from '@/features/agent';
import { OverviewPage } from '@/features/overview';
import { agentStoreReloadQueryKey } from '@/lib/query/agent-store';
import { SETTINGS_KEYS } from '@/lib/store/keys';
import { getSetting, setSetting } from '@/lib/store/settings-store';
import styles from './App.module.css';

type LayoutPrefs = {
  menu: MenuKey;
};

const DEFAULT_LAYOUT: LayoutPrefs = { menu: DEFAULT_MENU_KEY };

function readMenu(value: unknown): MenuKey {
  if (value && typeof value === 'object' && 'menu' in value) {
    const menu = (value as LayoutPrefs).menu;
    if (menu === 'chat' || menu === 'overview') return menu;
  }
  return DEFAULT_MENU_KEY;
}

/** 聊天运行时挂在组合根：切菜单只隐藏，不卸载、不取消任务 */
function AppShell() {
  const [activeKey, setActiveKey] = useState<MenuKey>(DEFAULT_MENU_KEY);
  const chat = useAgentChat();
  const workspaces = useWorkspaces(chat.selectWorkspace);
  const queryClient = useQueryClient();
  const seenStoreReload = useRef(0);
  const reloadFromStoreRef = useRef(chat.reloadFromStore);
  const menuPickedRef = useRef(false);

  useEffect(() => {
    reloadFromStoreRef.current = chat.reloadFromStore;
  });

  useEffect(() => {
    return queryClient.getQueryCache().subscribe((event) => {
      if (event.query.queryKey[0] !== agentStoreReloadQueryKey[0]) return;
      const next = event.query.state.data;
      if (typeof next !== 'number' || next <= seenStoreReload.current) return;
      seenStoreReload.current = next;
      reloadFromStoreRef.current();
    });
  }, [queryClient]);

  useEffect(() => {
    let cancelled = false;
    void getSetting<unknown>(SETTINGS_KEYS.layout, DEFAULT_LAYOUT).then((stored) => {
      if (cancelled || menuPickedRef.current) return;
      setActiveKey(readMenu(stored));
    });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!chat.sessionReady || !chat.workspaceId) return;
    workspaces.restore(chat.workspaceId);
  }, [chat.sessionReady, chat.workspaceId, workspaces.restore]);

  useEffect(() => {
    if (!chat.openFailed || !chat.workspaceId) return;
    workspaces.restore(chat.workspaceId);
  }, [chat.openFailed, chat.workspaceId, workspaces.restore]);

  const selectMenu = (key: MenuKey) => {
    menuPickedRef.current = true;
    setActiveKey(key);
    void setSetting(SETTINGS_KEYS.layout, { menu: key });
  };

  const openWorkspace = (id: string) => {
    workspaces.choose(id);
    selectMenu('chat');
  };

  return (
    <AppLayout
      items={MENU_ITEMS}
      activeKey={activeKey}
      title={
        activeKey === 'chat'
          ? chat.sessionTitle?.trim() || workspaces.selected?.name || '工作区'
          : undefined
      }
      contentKey={chat.workspaceId}
      siderExtra={
        <WorkspaceList
          workspaces={workspaces.workspaces}
          selectedId={activeKey === 'chat' ? workspaces.selectedId : undefined}
          overviewActive={activeKey === 'overview'}
          onSelectOverview={() => selectMenu('overview')}
          onSelect={openWorkspace}
          onAdd={() => {
            void workspaces.add();
          }}
          onRelocate={(id) => {
            void workspaces.relocate(id);
          }}
          onArchive={(id) => {
            void workspaces.archive(id);
          }}
          onRemove={(id) => {
            workspaces.remove(id);
          }}
        />
      }
    >
      <div className={styles.host}>
        {activeKey === 'overview' ? <OverviewPage /> : null}
        <div className={styles.pane} hidden={activeKey !== 'chat'}>
          <AgentPage
            chat={chat}
            workspace={workspaces.selected}
            unavailable={workspaces.selected ? !workspaces.selected.available : true}
          />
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
