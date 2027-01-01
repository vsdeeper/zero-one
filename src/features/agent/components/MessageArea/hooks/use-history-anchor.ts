import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import type { ChatMessage } from '../../../types';

type HistoryAnchorSnapshot = {
  height: number;
  top: number;
};

/** 加载更早历史后，等消息提交再按高度差把视口停在原位置 */
export function useHistoryAnchor(
  messages: ChatMessage[],
  boxRef: RefObject<HTMLDivElement | null>,
  holdPosition: () => void,
  releaseHold: () => void,
  syncPinned: () => void,
): {
  beginAnchor: () => void;
  finishAnchor: () => void;
} {
  const pendingRef = useRef<HistoryAnchorSnapshot | null>(null);
  const startedMessagesRef = useRef(messages);
  const loadedRef = useRef(false);
  const releaseHoldRef = useRef(releaseHold);
  const syncPinnedRef = useRef(syncPinned);
  const [anchorTick, setAnchorTick] = useState(0);

  useEffect(() => {
    releaseHoldRef.current = releaseHold;
    syncPinnedRef.current = syncPinned;
  }, [releaseHold, syncPinned]);

  useLayoutEffect(() => {
    const pending = pendingRef.current;
    const box = boxRef.current;
    if (!pending || !loadedRef.current || !box) return;
    // 加载完成后若消息还没换上，等下一次提交再还原，避免用旧高度把位置写回去
    if (messages === startedMessagesRef.current && box.scrollHeight === pending.height) return;
    box.scrollTop = pending.top + (box.scrollHeight - pending.height);
    pendingRef.current = null;
    loadedRef.current = false;
    releaseHoldRef.current();
    syncPinnedRef.current();
  }, [anchorTick, boxRef, messages]);

  useEffect(() => {
    if (anchorTick === 0) return;
    const frame = requestAnimationFrame(() => {
      if (!pendingRef.current) return;
      pendingRef.current = null;
      loadedRef.current = false;
      releaseHoldRef.current();
      syncPinnedRef.current();
    });
    return () => cancelAnimationFrame(frame);
  }, [anchorTick]);

  return {
    beginAnchor: () => {
      const box = boxRef.current;
      if (!box) return;
      startedMessagesRef.current = messages;
      loadedRef.current = false;
      pendingRef.current = { height: box.scrollHeight, top: box.scrollTop };
      holdPosition();
    },
    finishAnchor: () => {
      loadedRef.current = true;
      setAnchorTick((tick) => tick + 1);
    },
  };
}
