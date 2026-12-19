import '@testing-library/jest-dom/vitest';
import { afterEach, vi } from 'vitest';
import { cleanup } from '@testing-library/react';

// jsdom 环境下 mock 掉 Tauri 本地存储，避免触发真实 IPC
vi.mock('@/lib/store/settings-store', () => ({
  getSetting: vi.fn(async (_key: string, fallback: unknown) => fallback),
  setSetting: vi.fn(async () => undefined),
  patchSetting: vi.fn(async () => undefined),
  saveSettings: vi.fn(async () => undefined),
}));

// jsdom 没有 Tauri 窗口，窗口主题同步一律 mock
vi.mock('@/lib/api/window', () => ({
  setWindowTheme: vi.fn(async () => undefined),
  setTitleBarColor: vi.fn(async () => undefined),
}));

afterEach(() => {
  cleanup();
});

// matchMedia 桩（jsdom 不实现）
Object.defineProperty(window, 'matchMedia', {
  writable: true,
  value: (query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: vi.fn(),
    removeListener: vi.fn(),
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    dispatchEvent: vi.fn(),
  }),
});

// ResizeObserver 桩
class ResizeObserverStub {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
}
window.ResizeObserver = ResizeObserverStub;
globalThis.ResizeObserver = ResizeObserverStub;

// Bubble.List 自动滚动依赖 IntersectionObserver，jsdom 未实现
class IntersectionObserverStub {
  observe(): void {}
  unobserve(): void {}
  disconnect(): void {}
  takeRecords(): IntersectionObserverEntry[] {
    return [];
  }
  readonly root = null;
  readonly rootMargin = '';
  readonly thresholds = [];
}
window.IntersectionObserver = IntersectionObserverStub as unknown as typeof IntersectionObserver;
globalThis.IntersectionObserver = window.IntersectionObserver;

// getComputedStyle 桩（jsdom 对部分伪元素支持不完整）
window.getComputedStyle = vi.fn().mockImplementation(
  () =>
    ({
      getPropertyValue: vi.fn().mockReturnValue(''),
    }) as unknown as CSSStyleDeclaration,
);
