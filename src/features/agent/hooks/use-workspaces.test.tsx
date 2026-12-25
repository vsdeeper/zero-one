import { act, renderHook, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createTestQueryClient, createWrapper } from '@tests/render';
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
  name: '默认工作区',
  rootPath: 'C:\\app\\workspaces\\default',
  kind: 'default',
  available: true,
  createdAt: '2026-01-01T00:00:00Z',
  lastOpenedAt: '2026-01-01T00:00:00Z',
};

const projectWorkspace: WorkspaceDto = {
  id: 'project',
  name: 'zero-one',
  rootPath: 'D:\\work\\zero-one',
  kind: 'user',
  available: true,
  createdAt: '2026-01-01T00:00:00Z',
  lastOpenedAt: '2026-01-01T00:00:00Z',
};

describe('useWorkspaces', () => {
  beforeEach(() => {
    listWorkspaces.mockReset();
    removeWorkspace.mockReset();
    listWorkspaces.mockResolvedValue([defaultWorkspace, projectWorkspace]);
    removeWorkspace.mockResolvedValue(undefined);
  });

  it('移除成功后刷新失败时保留当前选择', async () => {
    const onSelect = vi.fn();
    const { result } = renderHook(() => useWorkspaces(onSelect), { wrapper: createWrapper() });
    await waitFor(() => {
      expect(result.current.selectedId).toBe('default');
    });

    act(() => {
      result.current.choose('project');
    });
    expect(result.current.selectedId).toBe('project');

    listWorkspaces.mockRejectedValueOnce(new Error('列表失败'));
    await act(async () => {
      await result.current.remove('project');
    });

    expect(removeWorkspace).toHaveBeenCalledWith('project');
    expect(result.current.selectedId).toBe('project');
    expect(result.current.workspaces.map((item) => item.id)).toEqual(['default', 'project']);
    expect(await screen.findByText('列表失败')).toBeInTheDocument();
  });

  it('拉取失效查询后重新拉取工作区列表', async () => {
    const client = createTestQueryClient();
    const onSelect = vi.fn();
    const { result } = renderHook(() => useWorkspaces(onSelect), {
      wrapper: createWrapper(client),
    });
    await waitFor(() => {
      expect(result.current.selectedId).toBe('default');
    });
    expect(listWorkspaces).toHaveBeenCalledTimes(1);

    const pulled: WorkspaceDto = {
      ...defaultWorkspace,
      rootPath: 'C:\\Users\\me\\.zeroone\\workspaces\\default',
    };
    listWorkspaces.mockResolvedValue([pulled]);
    await act(async () => {
      await client.invalidateQueries();
    });

    await waitFor(() => {
      expect(listWorkspaces).toHaveBeenCalledTimes(2);
    });
    await waitFor(() => {
      expect(result.current.workspaces[0]?.rootPath).toBe(pulled.rootPath);
    });
  });
});
