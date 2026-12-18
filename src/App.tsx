import { useState, type ComponentType } from 'react';
import Providers from '@/components/Providers';
import { AppLayout, DEFAULT_MENU_KEY, MENU_ITEMS, type MenuKey } from '@/components/layout';
import { ItemsPage } from '@/features/items';
import { OverviewPage } from '@/features/overview';

/** 菜单键到页面的唯一映射：新增 MenuKey 时这里会因缺少实现而编译报错 */
const PAGES: Record<MenuKey, ComponentType> = {
  overview: OverviewPage,
  items: ItemsPage,
};

export default function App() {
  const [activeKey, setActiveKey] = useState<MenuKey>(DEFAULT_MENU_KEY);
  const ActivePage = PAGES[activeKey];

  return (
    <Providers>
      <AppLayout items={MENU_ITEMS} activeKey={activeKey} onSelect={setActiveKey}>
        <ActivePage />
      </AppLayout>
    </Providers>
  );
}
