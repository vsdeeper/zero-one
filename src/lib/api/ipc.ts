import { invoke } from '@tauri-apps/api/core';
import type { ErrorCode } from './bindings/ErrorCode';

export type { ErrorCode };

/** 集中管理 IPC 命令名，组件中不再出现硬编码字符串。新增命令时在此登记 */
export const Command = {
  DbStatus: 'db_status',
  GetSyncData: 'get_sync_data',
  SetSyncConfig: 'set_sync_config',
  SyncPush: 'sync_push',
  SyncPull: 'sync_pull',
  SyncPreview: 'sync_preview',
  ApplyStartupPrefs: 'apply_startup_prefs',
  ApplyColorPickerPrefs: 'apply_color_picker_prefs',
  StartColorPick: 'start_color_pick',
  SetTitleBarColor: 'set_title_bar_color',
  SetProviderSecret: 'set_provider_secret',
  HasProviderSecret: 'has_provider_secret',
  DeleteProviderSecret: 'delete_provider_secret',
  ListProviderModels: 'list_provider_models',
  AgentSubscribe: 'agent_subscribe',
  AgentStart: 'agent_start',
  AgentCancel: 'agent_cancel',
  AgentSteer: 'agent_steer',
  AgentApprove: 'agent_approve',
  AgentAnswer: 'agent_answer',
  AgentGetPlan: 'agent_get_plan',
  AgentExecutePlan: 'agent_execute_plan',
  AgentOpenWorkspace: 'agent_open_workspace',
  AgentGetSession: 'agent_get_session',
  AgentListItems: 'agent_list_items',
  AgentUpdateSession: 'agent_update_session',
  AgentGetUsage: 'agent_get_usage',
  AgentStoreGeneration: 'agent_store_generation',
  WorkspaceList: 'workspace_list',
  WorkspaceAdd: 'workspace_add',
  WorkspaceArchive: 'workspace_archive',
  WorkspaceRemove: 'workspace_remove',
  WorkspaceRelocate: 'workspace_relocate',
  WorkspaceGitBranch: 'workspace_git_branch',
  OpenPath: 'open_path',
} as const;

/** 命令名联合类型，写错命令名在编译期就会报错 */
export type CommandName = (typeof Command)[keyof typeof Command];

/** IPC 调用失败：保留后端稳定错误码供界面分支；非后端结构化错误（如参数反序列化失败）时 code 为 null */
export class IpcError extends Error {
  readonly code: ErrorCode | null;

  constructor(message: string, code: ErrorCode | null) {
    super(message);
    this.name = 'IpcError';
    this.code = code;
  }
}

/** 把 Tauri 的任意错误（字符串或 { code, message }）归一为可读文本 */
export function toErrorMessage(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === 'object' && 'message' in error) {
    const message = (error as { message?: unknown }).message;
    if (typeof message === 'string') return message;
  }
  return String(error);
}

/** 取后端 `{ code, message }` 中的错误码 */
function toErrorCode(error: unknown): ErrorCode | null {
  if (error && typeof error === 'object' && 'code' in error) {
    const code = (error as { code?: unknown }).code;
    if (typeof code === 'string') return code as ErrorCode;
  }
  return null;
}

/** 类型化 IPC 统一入口：所有命令经此调用，便于替换、拦截与埋点 */
export async function call<T>(command: CommandName, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw new IpcError(toErrorMessage(error), toErrorCode(error));
  }
}
