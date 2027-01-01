const BOTTOM_GAP = 24;

/** 滚动容器是否已经贴底，用来决定新消息要不要继续跟着滚 */
export function isNearBottom(box: HTMLElement, gap = BOTTOM_GAP): boolean {
  return box.scrollHeight - box.scrollTop - box.clientHeight <= gap;
}

/** 把消息区滚到最新一条；容器尚未布局时跳过 */
export function scrollBoxToBottom(box: HTMLElement): void {
  if (box.clientHeight === 0) return;
  box.scrollTop = box.scrollHeight;
}
