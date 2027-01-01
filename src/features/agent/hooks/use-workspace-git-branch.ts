import { useEffect, useRef } from 'react';
import { useQuery } from '@tanstack/react-query';
import { getWorkspaceGitBranch, type WorkspaceDto } from '@/lib/api';

export const workspaceGitBranchQueryKey = (workspaceId: string, rootPath = '') =>
  ['workspace-git-branch', workspaceId, rootPath] as const;

/** 当前工作区的 git 分支；没有仓库或没有分支时为空 */
export function useWorkspaceGitBranch(
  workspace: WorkspaceDto | undefined,
  unavailable: boolean,
  running: boolean,
): string | undefined {
  const workspaceId = workspace?.id;
  const rootPath = workspace?.rootPath ?? '';
  const query = useQuery({
    queryKey: workspaceGitBranchQueryKey(workspaceId ?? '', rootPath),
    queryFn: () => (workspaceId ? getWorkspaceGitBranch(workspaceId) : Promise.resolve(null)),
    enabled: Boolean(workspaceId) && !unavailable,
    // 分支会被外部 checkout 改掉，不能沿用全局 30 秒新鲜期
    staleTime: 0,
    refetchOnWindowFocus: true,
  });
  const wasRunning = useRef(running);

  useEffect(() => {
    const ended = wasRunning.current && !running;
    wasRunning.current = running;
    if (!ended || !workspaceId || unavailable) return;
    void query.refetch();
  }, [query, running, unavailable, workspaceId]);

  return query.data ?? undefined;
}
