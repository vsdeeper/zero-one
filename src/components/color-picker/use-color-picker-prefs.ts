import { useSyncExternalStore } from 'react';
import {
  getColorPickerHydrated,
  getHotkeysPrefs,
  getToolsPrefs,
  setHotkeysPrefs,
  setToolsPrefs,
  subscribeColorPicker,
} from './store';

/** 订阅实用工具与快捷键偏好 */
export function useColorPickerPrefs() {
  const tools = useSyncExternalStore(subscribeColorPicker, getToolsPrefs, getToolsPrefs);
  const hotkeys = useSyncExternalStore(subscribeColorPicker, getHotkeysPrefs, getHotkeysPrefs);
  const hydrated = useSyncExternalStore(
    subscribeColorPicker,
    getColorPickerHydrated,
    getColorPickerHydrated,
  );
  return {
    tools,
    hotkeys,
    hydrated,
    setTools: setToolsPrefs,
    setHotkeys: setHotkeysPrefs,
  };
}
