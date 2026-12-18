import { useSyncExternalStore } from 'react';
import {
  getProvidersHydrated,
  getProvidersSettings,
  removeProviderEntry,
  setProvidersSettings,
  subscribeProvidersSettings,
  upsertProviderEntry,
} from './store';

/** 订阅模型供应商元数据 */
export function useProvidersSettings() {
  const settings = useSyncExternalStore(
    subscribeProvidersSettings,
    getProvidersSettings,
    getProvidersSettings,
  );
  const hydrated = useSyncExternalStore(
    subscribeProvidersSettings,
    getProvidersHydrated,
    getProvidersHydrated,
  );

  return {
    settings,
    hydrated,
    setSettings: setProvidersSettings,
    upsertEntry: upsertProviderEntry,
    removeEntry: removeProviderEntry,
  };
}
