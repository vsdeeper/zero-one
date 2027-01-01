import type { DurationValue } from '../../types';
import { formatElapsed } from '../../utils';

/** 本轮外层状态文案：区分进行中、正常结束与中断 */
export function formatTurnStatus(endedAt: number | null, interrupted = false): string {
  if (endedAt == null) return '工作中';
  return interrupted ? '已中断' : '已完成';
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
export function formatTurnTitle(
  startedAt: number,
  endedAt: number | null,
  now: number,
  interrupted = false,
): string {
  const { duration, unit } = getTurnDuration(startedAt, endedAt, now);
  return `${formatTurnStatus(endedAt, interrupted)} ${duration}${unit}`;
}
