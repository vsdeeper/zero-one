import type { DbStatusDto } from './bindings/DbStatusDto';
import { call, Command } from './ipc';

/** 类型由 ts-rs 生成，避免手写 union 与后端漂移 */
export type DbStatus = DbStatusDto;

/** 数据库连接状态 */
export function dbStatus(): Promise<DbStatus> {
  return call<DbStatus>(Command.DbStatus);
}
