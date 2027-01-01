import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';
import type { WorkspaceDto } from '@/lib/api';
import WorkspaceList from './WorkspaceList';

const workspaces: WorkspaceDto[] = [
  {
    id: 'default',
    name: '聊天',
    rootPath: 'C:\\app\\workspaces\\default',
    kind: 'default',
    available: true,
    createdAt: 1,
    lastOpenedAt: 1,
  },
  {
    id: 'project',
    name: 'project',
    rootPath: 'D:\\work\\project',
    kind: 'user',
    available: false,
    createdAt: 2,
    lastOpenedAt: 2,
  },
];

describe('WorkspaceList', () => {
  it('同一 Conversations 里点选工作台、聊天、工作区并提供添加', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    const onSelectOverview = vi.fn();
    const onAdd = vi.fn();
    renderWithProviders(
      <WorkspaceList
        workspaces={workspaces}
        selectedId="default"
        overviewActive={false}
        onSelectOverview={onSelectOverview}
        onSelect={onSelect}
        onAdd={onAdd}
        onRelocate={vi.fn()}
        onArchive={vi.fn()}
        onRemove={vi.fn()}
      />,
    );
    const chat = screen.getByText('聊天');
    const group = screen.getByText('工作区');
    expect(screen.getByText('工作台')).toBeInTheDocument();
    expect(chat.closest('li')?.querySelector('.anticon-message')).not.toBeNull();
    expect(chat.closest('li')).not.toHaveAttribute('title');
    expect(screen.getByText('工作台').closest('li')).not.toHaveAttribute('title');
    expect(chat.compareDocumentPosition(group) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByText('project（不可用）')).toBeInTheDocument();
    expect(screen.queryByText('添加工作区')).not.toBeInTheDocument();
    await user.click(screen.getByText('project（不可用）'));
    expect(onSelect).toHaveBeenCalledWith('project');
    await user.click(chat);
    expect(onSelect).toHaveBeenCalledWith('default');
    await user.click(screen.getByText('工作台'));
    expect(onSelectOverview).toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: '添加工作区' }));
    expect(onAdd).toHaveBeenCalled();
  });

  it('工作区菜单提供归档和删除', async () => {
    const user = userEvent.setup();
    const onArchive = vi.fn();
    const onRemove = vi.fn();
    renderWithProviders(
      <WorkspaceList
        workspaces={workspaces}
        selectedId="default"
        overviewActive={false}
        onSelectOverview={vi.fn()}
        onSelect={vi.fn()}
        onAdd={vi.fn()}
        onRelocate={vi.fn()}
        onArchive={onArchive}
        onRemove={onRemove}
      />,
    );
    const item = screen.getByText('project（不可用）').closest('li');
    const menuIcon = item?.querySelector('.ant-conversations-menu-icon');
    expect(menuIcon).not.toBeNull();
    await user.click(menuIcon!);
    await user.click(await screen.findByText('归档'));
    expect(onArchive).toHaveBeenCalledWith('project');
    await user.click(menuIcon!);
    await user.click(await screen.findByText('删除'));
    expect(onRemove).toHaveBeenCalledWith('project');
  });

  it('无自建工作区时仍保留工作区分组标题和添加按钮', async () => {
    const user = userEvent.setup();
    const onAdd = vi.fn();
    renderWithProviders(
      <WorkspaceList
        workspaces={[workspaces[0]]}
        selectedId="default"
        overviewActive={false}
        onSelectOverview={vi.fn()}
        onSelect={vi.fn()}
        onAdd={onAdd}
        onRelocate={vi.fn()}
        onArchive={vi.fn()}
        onRemove={vi.fn()}
      />,
    );
    expect(screen.getByText('聊天').closest('li')).not.toHaveAttribute('title');
    expect(screen.getByText('工作区')).toBeInTheDocument();
    expect(screen.queryByText('添加工作区')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '添加工作区' }));
    expect(onAdd).toHaveBeenCalled();
  });
});
