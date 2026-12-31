import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';
import type { WorkspaceDto } from '@/lib/api';
import WorkspaceList from './WorkspaceList';

const workspaces: WorkspaceDto[] = [
  {
    id: 'default',
    name: '默认工作区',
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
  it('点选工作区并提供添加', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    const onAdd = vi.fn();
    renderWithProviders(
      <WorkspaceList
        workspaces={workspaces}
        selectedId="default"
        onSelect={onSelect}
        onAdd={onAdd}
        onRelocate={vi.fn()}
        onRemove={vi.fn()}
      />,
    );
    expect(screen.getByText('默认工作区')).toBeInTheDocument();
    expect(screen.getByText('project（不可用）')).toBeInTheDocument();
    await user.click(screen.getByText('project（不可用）'));
    expect(onSelect).toHaveBeenCalledWith('project');
    await user.click(screen.getByText('添加工作区'));
    expect(onAdd).toHaveBeenCalled();
  });
});
