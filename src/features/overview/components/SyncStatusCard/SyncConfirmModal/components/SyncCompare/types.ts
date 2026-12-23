import type { Direction, SyncChanges } from '../../types';

export type Props = {
  direction: Direction;
  /** 本机库最后修改时间 */
  localTime?: string | null;
  /** 云盘最新快照的推送时间（取自文件名） */
  remoteTime?: Date | null;
  changes: SyncChanges;
  /** 将被覆盖的一侧有改动时的提示，有值时该侧转为警告态 */
  conflictHint?: string | null;
};
