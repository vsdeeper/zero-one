import { SNAPSHOT_PREFIX, SNAPSHOT_SUFFIX } from '@/constants/generated/syncConstants';
import { formatDateTime } from '@/utils/datetime';

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** 快照名格式：app-YYYYMMDD-HHmmss±HHMM[-序号].db，时间为本机时间并带时区偏移；前后缀以 Rust 为准 */
const SNAPSHOT_NAME = new RegExp(
  `^${escapeRegExp(SNAPSHOT_PREFIX)}(\\d{4})(\\d{2})(\\d{2})-(\\d{2})(\\d{2})(\\d{2})([+-])(\\d{2})(\\d{2})(?:-(\\d+))?${escapeRegExp(SNAPSHOT_SUFFIX)}$`,
);

/**
 * 把快照名转成可读时间文本，按本机时区格式化；
 * 同一秒内的序号快照附上序号，无法识别的名称原样返回。
 */
export function formatSnapshotTime(name: string): string {
  const time = parseSnapshotTime(name);
  if (!time) return name;
  const match = SNAPSHOT_NAME.exec(name);
  const serial = match?.[10];
  const text = formatDateTime(time);
  return serial ? `${text} #${serial}` : text;
}

/** 从快照名解析推送的绝对时间；无法识别时返回 null */
export function parseSnapshotTime(name: string): Date | null {
  const match = SNAPSHOT_NAME.exec(name);
  if (!match) return null;
  const [, year, month, day, hour, minute, second, sign, offsetHour, offsetMinute] = match;
  const offsetMinutes = (+offsetHour * 60 + +offsetMinute) * (sign === '+' ? 1 : -1);
  return new Date(
    Date.UTC(+year, +month - 1, +day, +hour, +minute, +second) - offsetMinutes * 60_000,
  );
}
