import { useEffect, type RefObject } from 'react';
import { stripNativeTitles } from '../utils';

/** 只观察侧栏列表：Conversations 会把文案写到条目的原生 title 上 */
export function useStripNativeTitles(rootRef: RefObject<HTMLElement | null>) {
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;

    stripNativeTitles(root);
    const observer = new MutationObserver((mutations) => {
      for (const mutation of mutations) {
        if (mutation.type === 'attributes' && mutation.target instanceof Element) {
          mutation.target.removeAttribute('title');
        }
        for (const node of mutation.addedNodes) {
          if (node instanceof Element) stripNativeTitles(node);
        }
      }
    });
    observer.observe(root, {
      subtree: true,
      childList: true,
      attributes: true,
      attributeFilter: ['title'],
    });
    return () => observer.disconnect();
  }, [rootRef]);
}
