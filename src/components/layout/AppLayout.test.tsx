import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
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

import AppLayout from './AppLayout';
import { DEFAULT_MENU_KEY, MENU_ITEMS } from './constants';

function renderLayout() {
  return renderWithProviders(
    <AppLayout items={MENU_ITEMS} activeKey={DEFAULT_MENU_KEY} siderExtra={<div>工作台</div>}>
      <div>工作台内容</div>
    </AppLayout>,
  );
}

describe('AppLayout', () => {
  it('渲染侧栏导航、当前页标题与设置入口', () => {
    renderLayout();
    expect(within(screen.getByRole('complementary')).getByText('工作台')).toBeInTheDocument();
    expect(screen.getByRole('banner')).toHaveTextContent('工作台');
    expect(screen.getByText('设置')).toBeInTheDocument();
  });

  it('侧栏不再提供对话菜单', () => {
    renderLayout();
    expect(screen.getByRole('banner')).toHaveTextContent('工作台');
    expect(screen.getByText('工作台内容')).toBeInTheDocument();
    expect(screen.queryByText('对话')).not.toBeInTheDocument();
  });

  it('点击设置入口打开弹窗', async () => {
    const user = userEvent.setup();
    renderLayout();
    await user.click(screen.getByRole('button', { name: /设置/ }));
    expect(await screen.findByText('明暗')).toBeInTheDocument();
  });
});
