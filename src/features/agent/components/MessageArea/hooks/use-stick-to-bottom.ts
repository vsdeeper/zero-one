import { useEffect, useLayoutEffect, useRef, type RefObject } from 'react';
import type { ChatMessage } from '../../../types';
import { isNearBottom, scrollBoxToBottom } from '../utils';

/** 打开会话或消息更新时贴底；用户上翻后不再强行拉回 */
export function useStickToBottom(
  resetKey: string | undefined,
  messages: ChatMessage[],
): {
  boxRef: RefObject<HTMLDivElement | null>;
  contentRef: RefObject<HTMLDivElement | null>;
  holdPosition: () => void;
  releaseHold: () => void;
  syncPinned: () => void;
} {
  const boxRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const pinnedRef = useRef(true);
  const holdingRef = useRef(false);

  const scrollIfPinned = () => {
    const box = boxRef.current;
    if (!box || !pinnedRef.current || holdingRef.current) return;
    scrollBoxToBottom(box);
  };

  useLayoutEffect(() => {
    pinnedRef.current = true;
    scrollIfPinned();
  }, [resetKey]);

  useLayoutEffect(() => {
    scrollIfPinned();
  }, [messages]);

  useEffect(() => {
    const box = boxRef.current;
    const content = contentRef.current;
    const observer = new ResizeObserver(() => {
      scrollIfPinned();
    });
    // 外层高度固定，视口变化看盒子；折叠和流式增高看内容
    if (box) observer.observe(box);
    if (content) observer.observe(content);
    return () => observer.disconnect();
  }, [messages]);

  return {
    boxRef,
    contentRef,
    holdPosition: () => {
      holdingRef.current = true;
    },
    releaseHold: () => {
      holdingRef.current = false;
    },
    syncPinned: () => {
      const box = boxRef.current;
      if (!box) return;
      pinnedRef.current = isNearBottom(box);
    },
  };
}
