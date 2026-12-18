import { NEW_TAG, PRUNE_TAG, PULL_TARGET_TAG } from '../../../constants';
import type { SnapshotRowStatus } from '../../types';

/** 各状态的行尾标记，普通快照不标 */
export const STATUS_TAG: Record<SnapshotRowStatus, { text: string; color: string } | null> = {
  new: { text: NEW_TAG, color: 'success' },
  prune: { text: PRUNE_TAG, color: 'error' },
  target: { text: PULL_TARGET_TAG, color: 'processing' },
  normal: null,
};
