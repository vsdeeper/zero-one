import { renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createWrapper } from '@tests/render';
import type { WorkspaceDto } from '@/lib/api';
import { useWorkspaceGitBranch } from './use-workspace-git-branch';

const { getWorkspaceGitBranch } = vi.hoisted(() => ({
  getWorkspaceGitBranch: vi.fn(),
}));

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return {
    ...actual,
    getWorkspaceGitBranch,
  };
});

const workspace: WorkspaceDto = {
  id: 'project',
  name: 'project',
  rootPath: 'D:\\work\\project',
  kind: 'user',
  available: true,
  createdAt: 1,
  lastOpenedAt: 1,
};

describe('useWorkspaceGitBranch', () => {
  beforeEach(() => {
    getWorkspaceGitBranch.mockReset();
    getWorkspaceGitBranch.mockResolvedValue('feature/harness-m5');
  });

  it('可用工作区读取当前分支', async () => {
    const { result } = renderHook(() => useWorkspaceGitBranch(workspace, false, false), {
      wrapper: createWrapper(),
    });
    await waitFor(() => {
      expect(result.current).toBe('feature/harness-m5');
    });
    expect(getWorkspaceGitBranch).toHaveBeenCalledWith('project');
  });

  it('工作区不可用时不读取分支', () => {
    const { result } = renderHook(() => useWorkspaceGitBranch(workspace, true, false), {
      wrapper: createWrapper(),
    });
    expect(result.current).toBeUndefined();
    expect(getWorkspaceGitBranch).not.toHaveBeenCalled();
  });

  it('本轮执行结束后重新读取分支', async () => {
    const { rerender } = renderHook(
      ({ running }) => useWorkspaceGitBranch(workspace, false, running),
      {
        wrapper: createWrapper(),
        initialProps: { running: true },
      },
    );
    await waitFor(() => {
      expect(getWorkspaceGitBranch).toHaveBeenCalledTimes(1);
    });
    getWorkspaceGitBranch.mockResolvedValue('main');
    rerender({ running: false });
    await waitFor(() => {
      expect(getWorkspaceGitBranch).toHaveBeenCalledTimes(2);
    });
  });

  it('同一工作区改路径后重新读取分支', async () => {
    const { rerender } = renderHook(({ current }) => useWorkspaceGitBranch(current, false, false), {
      wrapper: createWrapper(),
      initialProps: { current: workspace },
    });
    await waitFor(() => {
      expect(getWorkspaceGitBranch).toHaveBeenCalledTimes(1);
    });
    getWorkspaceGitBranch.mockResolvedValue('main');
    rerender({ current: { ...workspace, rootPath: 'D:\\work\\moved' } });
    await waitFor(() => {
      expect(getWorkspaceGitBranch).toHaveBeenCalledTimes(2);
    });
  });
});
