import type { DurationValue } from './types';

/** 耗时单位由小到大排列；next 是进位到下一单位所需的数量 */
export const DURATION_UNITS: { unit: DurationValue['unit']; next?: number }[] = [
  { unit: '毫秒', next: 1000 },
  { unit: '秒', next: 60 },
  { unit: '分钟', next: 60 },
  { unit: '小时' },
];

/** 结果卡片内容区的最大高度，包含上下内边距 */
export const TOOL_RESULT_MAX_HEIGHT = 225;

/** 小尺寸卡片内容区单侧内边距对应的 CSS 变量后缀；变量前缀随主题配置变化，上下内边距合计为它的两倍 */
export const TOOL_RESULT_BODY_PADDING_VAR_SUFFIX = '-card-body-padding-sm';

/** 与 Listy 虚拟滚动条一致：滚动或悬停后约 3 秒再隐藏 */
export const SCROLLBAR_HIDE_DELAY_MS = 3000;

/** 自动收起交互的默认延迟，避免过程太快看起来像闪一下 */
export const AUTO_COLLAPSE_DELAY_MS = 800;
