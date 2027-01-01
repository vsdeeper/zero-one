import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createWrapper } from '@tests/render';
import type { WorkspaceDto } from '@/lib/api';

const { listWorkspaces, removeWorkspace } = vi.hoisted(() => ({
  listWorkspaces: vi.fn(),
  removeWorkspace: vi.fn(),
}));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return { ...actual, listWorkspaces, removeWorkspace };
});

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: vi.fn(),
}));

import { useWorkspaces } from './use-workspaces';

const defaultWorkspace: WorkspaceDto = {
  id: 'default',
  name: '聊天',
  rootPath: 'C:\\app\\workspaces\\default',
  kind: 'default',
  available: true,
  createdAt: 1767225600000,
  lastOpenedAt: 1767225600000,
};

const userWorkspace: WorkspaceDto = {
  id: 'project',
  name: 'project',
  rootPath: 'D:\\work\\project',
  kind: 'user',
  available: true,
  createdAt: 1767225600000,
  lastOpenedAt: 1767225600000,
};

describe('useWorkspaces', () => {
  beforeEach(() => {
    listWorkspaces.mockReset();
    removeWorkspace.mockReset();
    listWorkspaces.mockResolvedValue([defaultWorkspace]);
    removeWorkspace.mockResolvedValue(undefined);
  });

  it('未点选时不自动选中工作区', async () => {
    const onSelect = vi.fn();
    const { result } = renderHook(() => useWorkspaces(onSelect), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.workspaces).toHaveLength(1));
    expect(result.current.selectedId).toBeUndefined();
    expect(onSelect).not.toHaveBeenCalled();
  });

  it('点选后立刻高亮，不等打开接口返回', async () => {
    const onSelect = vi.fn();
    const { result } = renderHook(() => useWorkspaces(onSelect), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.workspaces).toHaveLength(1));
    act(() => {
      result.current.choose('default');
    });
    expect(result.current.selectedId).toBe('default');
    expect(onSelect).toHaveBeenCalledWith('default');
  });

  it('删除确认取消后不调用删除', async () => {
    const user = userEvent.setup();
    listWorkspaces.mockResolvedValue([defaultWorkspace, userWorkspace]);
    const { result } = renderHook(() => useWorkspaces(vi.fn()), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.workspaces).toHaveLength(2));

    act(() => {
      result.current.remove('project');
    });
    expect(await screen.findByRole('dialog')).toHaveTextContent('删除工作区');
    expect(screen.getByRole('dialog')).toHaveTextContent(
      '删除后会删除工作区登记、对话与本机计划文件，不会删除项目文件夹。确定删除 project？',
    );
    await user.click(screen.getByRole('button', { name: /取\s*消/ }));
    expect(removeWorkspace).not.toHaveBeenCalled();
  });

  it('删除确认后才调用删除', async () => {
    const user = userEvent.setup();
    listWorkspaces.mockResolvedValue([defaultWorkspace, userWorkspace]);
    const { result } = renderHook(() => useWorkspaces(vi.fn()), { wrapper: createWrapper() });
    await waitFor(() => expect(result.current.workspaces).toHaveLength(2));

    act(() => {
      result.current.remove('project');
    });
    await user.click(await screen.findByRole('button', { name: /删\s*除/ }));
    await waitFor(() => expect(removeWorkspace).toHaveBeenCalledWith('project'));
  });
});
