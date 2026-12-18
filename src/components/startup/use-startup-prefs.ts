import { useSyncExternalStore } from 'react';
import {
  getStartupHydrated,
  getStartupPrefs,
  setStartupPrefs,
  subscribeStartupPrefs,
} from './store';

/** 订阅启动与关闭偏好外部 store */
export function useStartupPrefs() {
  const prefs = useSyncExternalStore(subscribeStartupPrefs, getStartupPrefs, getStartupPrefs);
  const hydrated = useSyncExternalStore(
    subscribeStartupPrefs,
    getStartupHydrated,
    getStartupHydrated,
  );
  return { prefs, hydrated, setPrefs: setStartupPrefs };
}
