import type { BubbleListProps } from '@ant-design/x';

/** 关掉列表自身高度上限和内部滚动，让外层消息区成为唯一滚动容器 */
export const BUBBLE_LIST_STYLES: BubbleListProps['styles'] = {
  root: { maxHeight: 'none' },
  scroll: { maxHeight: 'none', overflow: 'visible' },
};
