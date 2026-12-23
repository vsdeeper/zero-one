import { SETTINGS_KEYS } from '@/lib/store/keys';
import { getSetting, setSetting } from '@/lib/store/settings-store';
import { DEFAULT_PROVIDERS_SETTINGS } from './constants';
import type { ProviderEntry, ProvidersSettings } from './types';
import { normalizeProvidersSettings } from './utils';

/**
 * 模型供应商元数据外部 store（无 API Key）。
 * 持久化 settings.json 的 providers；密钥走 Rust 凭据库。
 */
type ProvidersStoreState = {
  currentSettings: ProvidersSettings;
  hydrated: boolean;
  listeners: Set<() => void>;
};

// 开发时 cargo test 会重写生成的常量文件，热更新会重新执行本模块；状态放在全局，避免内存中的供应商列表回到空列表
const globalStore = globalThis as typeof globalThis & {
  __zeroOneProvidersStore?: ProvidersStoreState;
};

const state: ProvidersStoreState = (globalStore.__zeroOneProvidersStore ??= {
  currentSettings: { ...DEFAULT_PROVIDERS_SETTINGS, items: [] },
  hydrated: false,
  listeners: new Set(),
});

function notify(): void {
  state.listeners.forEach((listener) => listener());
}

export function getProvidersSettings(): ProvidersSettings {
  return state.currentSettings;
}

export function getProvidersHydrated(): boolean {
  return state.hydrated;
}

export function subscribeProvidersSettings(listener: () => void): () => void {
  state.listeners.add(listener);
  return () => {
    state.listeners.delete(listener);
  };
}

export async function setProvidersSettings(next: ProvidersSettings): Promise<void> {
  state.currentSettings = next;
  notify();
  await setSetting(SETTINGS_KEYS.providers, next);
}

/** 替换或追加一条供应商元数据 */
export async function upsertProviderEntry(entry: ProviderEntry): Promise<void> {
  const items = [...state.currentSettings.items];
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
    items: state.currentSettings.items.filter((item) => item.id !== providerId),
  });
}

export async function hydrateProvidersSettings(): Promise<void> {
  const stored = await getSetting<unknown>(SETTINGS_KEYS.providers, DEFAULT_PROVIDERS_SETTINGS);
  state.currentSettings = normalizeProvidersSettings(stored) ?? {
    items: [...DEFAULT_PROVIDERS_SETTINGS.items],
  };
  state.hydrated = true;
  notify();
}
