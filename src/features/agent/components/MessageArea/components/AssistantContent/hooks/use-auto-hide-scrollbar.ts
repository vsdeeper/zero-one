import { useCallback, useEffect, useRef, useState } from 'react';
import { SCROLLBAR_HIDE_DELAY_MS } from '../constants';

/** 原生滚动条在滚动或悬停时显示，停下或离开后再延迟收起 */
export function useAutoHideScrollbar() {
  const [visible, setVisible] = useState(false);
  const visibleRef = useRef(false);
  const timerRef = useRef<number | undefined>(undefined);

  const scheduleHide = useCallback(() => {
    window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => {
      visibleRef.current = false;
      setVisible(false);
    }, SCROLLBAR_HIDE_DELAY_MS);
  }, []);

  const reveal = useCallback(() => {
    visibleRef.current = true;
    setVisible(true);
    scheduleHide();
  }, [scheduleHide]);

  const onMouseLeave = useCallback(() => {
    if (visibleRef.current) scheduleHide();
  }, [scheduleHide]);

  useEffect(() => {
    return () => {
      window.clearTimeout(timerRef.current);
    };
  }, []);

  return {
    visible,
    onScroll: reveal,
    onMouseEnter: reveal,
    onMouseLeave,
  };
}
