import type { SyncPreview } from '@/lib/api';

/** 同步方向 */
export type Direction = 'push' | 'pull';

export type Props = {
  open: boolean;
  direction: Direction;
  preview?: SyncPreview;
  loading: boolean;
  submitting: boolean;
  onCancel: () => void;
  onConfirm: () => void;
};

/** 上次成功同步后各侧是否有改动；没有同步记录时两侧都按无改动处理，不下结论 */
export type SyncChanges = { local: boolean; remote: boolean };

/** 快照预览行状态：new 本次推送将生成、prune 推送后将清理、target 拉取将恢复 */
export type SnapshotRowStatus = 'new' | 'prune' | 'target' | 'normal';

export type SnapshotRow = {
  key: string;
  label: string;
  /** 原始快照文件名，本次推送生成的行没有 */
  fileName?: string;
  status: SnapshotRowStatus;
};
