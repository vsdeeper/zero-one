import { call, Command } from './ipc';

/** 用系统默认程序打开工作区内的本地文件或目录 */
export function openPath(path: string, workspaceRoot: string): Promise<void> {
  return call<void>(Command.OpenPath, { path, workspaceRoot });
}
