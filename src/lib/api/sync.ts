import type { SyncDataDto } from './bindings/SyncDataDto';
import type { SyncPreviewDto } from './bindings/SyncPreviewDto';
import { call, Command } from './ipc';

/** 对外统一命名，类型由 ts-rs 生成，避免手写与后端漂移 */
export type SyncData = SyncDataDto;
export type SyncPreview = SyncPreviewDto;

/** 读取同步数据（云盘目录 + 最近同步状态） */
export function getSyncData(): Promise<SyncData> {
  return call<SyncData>(Command.GetSyncData);
}

/** 更新云盘同步目录 */
export function setSyncConfig(remoteDataDir: string): Promise<SyncData> {
  return call<SyncData>(Command.SetSyncConfig, { remoteDataDir });
}

/** 推送本机数据到云盘 */
export function pushSync(): Promise<SyncData> {
  return call<SyncData>(Command.SyncPush);
}

/** 从云盘拉取最新快照 */
export function pullSync(): Promise<SyncData> {
  return call<SyncData>(Command.SyncPull);
}

/** 读取同步预览（云盘快照实况 + 本次操作影响） */
export function getSyncPreview(): Promise<SyncPreview> {
  return call<SyncPreview>(Command.SyncPreview);
}
