import type { DurationValue } from '../../types';
import { formatElapsed } from '../../utils';

/** 本轮外层状态文案：区分进行中与结束后 */
export function formatTurnStatus(endedAt: number | null): string {
  return endedAt == null ? '工作中 用时' : '已完成 用时';
}

/** 本轮外层总用时：进行中累计用时，结束后固定总用时 */
export function getTurnDuration(
  startedAt: number,
  endedAt: number | null,
  now: number,
): DurationValue {
  return formatElapsed((endedAt ?? now) - startedAt);
}

/** 本轮外层折叠标题：进行中累计用时，结束后固定总用时 */
export function formatTurnTitle(startedAt: number, endedAt: number | null, now: number): string {
  const { duration, unit } = getTurnDuration(startedAt, endedAt, now);
  return `${formatTurnStatus(endedAt)} ${duration}${unit}`;
}
