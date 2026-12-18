import { applyStartupPrefs, type StartupPrefs } from '@/lib/api';
import { SETTINGS_KEYS } from '@/lib/store/keys';
import { getSetting, setSetting } from '@/lib/store/settings-store';
import { DEFAULT_STARTUP_PREFS } from './constants';

/**
 * 启动与关闭偏好外部 store（配合 useSyncExternalStore）。
 * 持久化走 settings.json 的 startup 分组；行为生效经 apply_startup_prefs 交给 Rust。
 */
let currentPrefs: StartupPrefs = { ...DEFAULT_STARTUP_PREFS };
let hydrated = false;
const listeners = new Set<() => void>();

function notify(): void {
  listeners.forEach((listener) => listener());
}

function isStartupPrefs(value: unknown): value is StartupPrefs {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate.autostart === 'boolean' &&
    typeof candidate.closeToTray === 'boolean' &&
    typeof candidate.startInTray === 'boolean'
  );
}

function samePrefs(a: StartupPrefs, b: StartupPrefs): boolean {
  return (
    a.autostart === b.autostart &&
    a.closeToTray === b.closeToTray &&
    a.startInTray === b.startInTray
  );
}

export function getStartupPrefs(): StartupPrefs {
  return currentPrefs;
}

export function getStartupHydrated(): boolean {
  return hydrated;
}

export function subscribeStartupPrefs(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** 更新偏好：内存 → 落盘 → 通知 Rust 应用 */
export async function setStartupPrefs(next: StartupPrefs): Promise<void> {
  if (samePrefs(next, currentPrefs)) return;
  currentPrefs = next;
  notify();
  await setSetting(SETTINGS_KEYS.startup, next);
  // Rust 已在启动时读过盘；此处同步即时行为。非桌面环境（单测）忽略失败
  try {
    await applyStartupPrefs(next);
  } catch {
    // ignore
  }
}

/** 启动时从 settings.json 读取；桌面端再同步给 Rust（与启动读盘对齐） */
export async function hydrateStartupPrefs(): Promise<void> {
  const stored = await getSetting<unknown>(SETTINGS_KEYS.startup, DEFAULT_STARTUP_PREFS);
  const prefs = isStartupPrefs(stored) ? stored : DEFAULT_STARTUP_PREFS;
  currentPrefs = prefs;
  hydrated = true;
  notify();
  try {
    await applyStartupPrefs(prefs);
  } catch {
    // ignore
  }
}
