import { useSyncExternalStore } from 'react';

function readDocumentTheme(): 'light' | 'dark' {
  return document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light';
}

/** 监听应用写到 html[data-theme] 的实际主题，跟随用户在设置中选择的深浅模式 */
function subscribeDocumentTheme(onChange: () => void) {
  const observer = new MutationObserver(onChange);
  observer.observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['data-theme'],
  });
  return () => observer.disconnect();
}

export function useDocumentTheme() {
  return useSyncExternalStore(subscribeDocumentTheme, readDocumentTheme, () => 'light' as const);
}
