import { useEffect, useState } from 'react';
import { AUTO_COLLAPSE_DELAY_MS } from '../constants';

/** 本轮里刚进入应收起状态时先保持展开，历史记录直接收起 */
export function useAutoCollapseHold(ready: boolean): boolean {
  const [trackedReady, setTrackedReady] = useState(ready);
  const [sawLive, setSawLive] = useState(!ready);
  const [expired, setExpired] = useState(false);

  if (ready !== trackedReady) {
    setTrackedReady(ready);
    if (!ready) {
      setSawLive(true);
    }
    setExpired(false);
  }

  useEffect(() => {
    if (!ready || !sawLive) return;
    const timer = window.setTimeout(() => {
      setExpired(true);
    }, AUTO_COLLAPSE_DELAY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [ready, sawLive]);

  return ready && sawLive && !expired;
}
