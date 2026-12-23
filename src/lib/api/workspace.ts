import type { WorkspaceDto } from './bindings/WorkspaceDto';
import type { WorkspaceKind } from './bindings/WorkspaceKind';
import { call, Command } from './ipc';

export type { WorkspaceDto, WorkspaceKind };

/** 列出已登记工作区，包含可用性 */
export function listWorkspaces(): Promise<WorkspaceDto[]> {
  return call<WorkspaceDto[]>(Command.WorkspaceList);
}

/** 登记项目目录 */
export function addWorkspace(rootPath: string): Promise<WorkspaceDto> {
  return call<WorkspaceDto>(Command.WorkspaceAdd, { rootPath });
}

/** 移除工作区登记，不删除项目文件夹 */
export function removeWorkspace(id: string): Promise<void> {
  return call<void>(Command.WorkspaceRemove, { id });
}

/** 为工作区重新指定路径 */
export function relocateWorkspace(id: string, rootPath: string): Promise<WorkspaceDto> {
  return call<WorkspaceDto>(Command.WorkspaceRelocate, { id, rootPath });
}
