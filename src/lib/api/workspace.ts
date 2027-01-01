import type { WorkspaceDto } from './bindings/WorkspaceDto';
import type { WorkspaceKind } from './bindings/WorkspaceKind';
import { call, Command } from './ipc';

export type { WorkspaceDto, WorkspaceKind };

/** 列出未归档的工作区，包含可用性 */
export function listWorkspaces(): Promise<WorkspaceDto[]> {
  return call<WorkspaceDto[]>(Command.WorkspaceList);
}

/** 登记项目目录；若该目录对应已归档工作区则恢复原登记 */
export function addWorkspace(rootPath: string): Promise<WorkspaceDto> {
  return call<WorkspaceDto>(Command.WorkspaceAdd, { rootPath });
}

/** 归档工作区：从列表隐藏，保留登记、对话与计划 */
export function archiveWorkspace(id: string): Promise<void> {
  return call<void>(Command.WorkspaceArchive, { id });
}

/** 删除工作区登记、对话与本机计划，不删除项目文件夹 */
export function removeWorkspace(id: string): Promise<void> {
  return call<void>(Command.WorkspaceRemove, { id });
}

/** 为工作区重新指定路径 */
export function relocateWorkspace(id: string, rootPath: string): Promise<WorkspaceDto> {
  return call<WorkspaceDto>(Command.WorkspaceRelocate, { id, rootPath });
}

/** 读取工作区当前 git 分支；没有仓库或没有分支时返回 null */
export function getWorkspaceGitBranch(id: string): Promise<string | null> {
  return call<string | null>(Command.WorkspaceGitBranch, { id });
}
