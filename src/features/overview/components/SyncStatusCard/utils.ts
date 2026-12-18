import { SNAPSHOT_PREFIX, SNAPSHOT_SUFFIX } from '@/constants/generated/syncConstants';

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

/** 快照名格式：app-YYYYMMDD-HHmm[ss][-序号].db，时间部分为生成时的系统本地时间；前后缀以 Rust 为准 */
const SNAPSHOT_NAME = new RegExp(
  `^${escapeRegExp(SNAPSHOT_PREFIX)}(\\d{4})(\\d{2})(\\d{2})-(\\d{2})(\\d{2})(\\d{2})?(?:-(\\d+))?${escapeRegExp(SNAPSHOT_SUFFIX)}$`,
);

/**
 * 把快照名转成可读时间文本，与文件名时间一致、不做时区换算；
 * 同一秒内的序号快照附上序号，无法识别的名称原样返回。
 */
export function formatSnapshotTime(name: string): string {
  const match = SNAPSHOT_NAME.exec(name);
  if (!match) return name;
  const [, year, month, day, hour, minute, second, serial] = match;
  const time = `${year}-${month}-${day} ${hour}:${minute}${second ? `:${second}` : ''}`;
  return serial ? `${time} #${serial}` : time;
}

/** 从快照名解析推送时间（按本机时区解释文件名时间）；无法识别时返回 null */
export function parseSnapshotTime(name: string): Date | null {
  const match = SNAPSHOT_NAME.exec(name);
  if (!match) return null;
  const [, year, month, day, hour, minute, second = '0'] = match;
  return new Date(+year, +month - 1, +day, +hour, +minute, +second);
}
