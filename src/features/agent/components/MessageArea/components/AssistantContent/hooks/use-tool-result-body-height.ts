import { useCallback, useState } from 'react';
import { getToolResultBodyHeight } from '../utils';

/** 结果区挂载后按卡片内边距计算可用高度，由列表、文件和原文各自滚动 */
export function useToolResultBodyHeight() {
  const [height, setHeight] = useState<number>();

  const ref = useCallback((node: HTMLDivElement | null) => {
    if (node) setHeight(getToolResultBodyHeight(node));
  }, []);

  return { ref, height };
}
