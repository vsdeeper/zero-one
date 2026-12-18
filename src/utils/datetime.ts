import dayjs, { type ConfigType } from 'dayjs';
import 'dayjs/locale/zh-cn';
import relativeTime from 'dayjs/plugin/relativeTime';
import { DATE_TIME_FORMAT } from '@/constants/datetime';

// 插件与语言是 dayjs 全局状态，集中在这里注册，避免依赖某个组件先被加载
dayjs.extend(relativeTime);
dayjs.locale('zh-cn');

/** 按格式输出日期时间文本，默认精确到秒 */
export function formatDateTime(value: ConfigType, format: string = DATE_TIME_FORMAT): string {
  return dayjs(value).format(format);
}

/** 相对当前时间的中文描述，如「3 分钟前」 */
export function formatRelativeTime(value: ConfigType): string {
  return dayjs(value).fromNow();
}
