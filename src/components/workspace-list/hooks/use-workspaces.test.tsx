import { act, renderHook, waitFor } from '@testing-library/react';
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
  name: '默认工作区',
  rootPath: 'C:\\app\\workspaces\\default',
  kind: 'default',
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
});
