import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';

// 设置弹窗依赖主题 Context，这里替换为静态桩
vi.mock('@/components/theme', () => ({
  useThemeMode: () => ({
    mode: 'light',
    preference: 'light',
    hydrated: true,
    setMode: vi.fn(),
    toggle: vi.fn(),
  }),
}));

import { APP_NAME } from '@/constants/app';
import AppLayout from './AppLayout';
import { DEFAULT_MENU_KEY, MENU_ITEMS } from './constants';
import type { MenuKey } from './types';

function renderLayout() {
  function Harness() {
    const [activeKey, setActiveKey] = useState<MenuKey>(DEFAULT_MENU_KEY);
    return (
      <AppLayout items={MENU_ITEMS} activeKey={activeKey} onSelect={setActiveKey}>
        {activeKey === 'overview' ? <div>工作台内容</div> : <div>条目内容</div>}
      </AppLayout>
    );
  }
  return renderWithProviders(<Harness />);
}

describe('AppLayout', () => {
  it('渲染品牌、菜单、当前页标题与设置入口', () => {
    renderLayout();
    expect(screen.getByText(APP_NAME)).toBeInTheDocument();
    expect(screen.getByRole('menu')).toHaveTextContent('工作台');
    expect(screen.getByRole('banner')).toHaveTextContent('工作台');
    expect(screen.getByText('设置')).toBeInTheDocument();
  });

  it('点击菜单切换页头标题与主内容区', async () => {
    const user = userEvent.setup();
    renderLayout();
    expect(screen.getByRole('heading', { level: 4, name: '工作台' })).toBeInTheDocument();
    expect(screen.getByText('工作台内容')).toBeInTheDocument();
    await user.click(screen.getByText('示例条目'));
    expect(await screen.findByText('条目内容')).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 4, name: '示例条目' })).toBeInTheDocument();
  });

  it('点击设置入口打开弹窗', async () => {
    const user = userEvent.setup();
    renderLayout();
    await user.click(screen.getByRole('button', { name: /设置/ }));
    expect(await screen.findByText('明暗')).toBeInTheDocument();
  });
});
