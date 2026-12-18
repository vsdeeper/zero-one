import { SETTINGS_KEYS } from '@/lib/store/keys';
import { getSetting, setSetting } from '@/lib/store/settings-store';
import { DEFAULT_PROVIDERS_SETTINGS } from './constants';
import type { ProviderEntry, ProvidersSettings } from './types';
import { normalizeProvidersSettings } from './utils';

/**
 * 模型供应商元数据外部 store（无 API Key）。
 * 持久化 settings.json 的 providers；密钥走 Rust 凭据库。
 */
let currentSettings: ProvidersSettings = { ...DEFAULT_PROVIDERS_SETTINGS, items: [] };
let hydrated = false;
const listeners = new Set<() => void>();

function notify(): void {
  listeners.forEach((listener) => listener());
}

export function getProvidersSettings(): ProvidersSettings {
  return currentSettings;
}

export function getProvidersHydrated(): boolean {
  return hydrated;
}

export function subscribeProvidersSettings(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export async function setProvidersSettings(next: ProvidersSettings): Promise<void> {
  currentSettings = next;
  notify();
  await setSetting(SETTINGS_KEYS.providers, next);
}

/** 替换或追加一条供应商元数据 */
export async function upsertProviderEntry(entry: ProviderEntry): Promise<void> {
  const items = [...currentSettings.items];
  const index = items.findIndex((item) => item.id === entry.id);
  if (index >= 0) {
    items[index] = entry;
  } else {
    items.push(entry);
  }
  await setProvidersSettings({ items });
}

export async function removeProviderEntry(providerId: string): Promise<void> {
  await setProvidersSettings({
    items: currentSettings.items.filter((item) => item.id !== providerId),
  });
}

export async function hydrateProvidersSettings(): Promise<void> {
  const stored = await getSetting<unknown>(SETTINGS_KEYS.providers, DEFAULT_PROVIDERS_SETTINGS);
  currentSettings = normalizeProvidersSettings(stored) ?? {
    items: [...DEFAULT_PROVIDERS_SETTINGS.items],
  };
  hydrated = true;
  notify();
}
