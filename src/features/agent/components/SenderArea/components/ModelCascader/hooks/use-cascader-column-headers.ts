import { useLayoutEffect, useRef, useState } from 'react';

const MENU_SELECTOR = '.ant-cascader-menus > .ant-cascader-menu';

function sameWidths(prev: number[], next: number[]): boolean {
  return prev.length === next.length && prev.every((width, index) => width === next[index]);
}

/** 跟踪级联弹层各列宽度，供列标题与菜单对齐 */
export function useCascaderColumnHeaders(open: boolean) {
  const popupRef = useRef<HTMLDivElement>(null);
  const [columnWidths, setColumnWidths] = useState<number[]>([]);

  useLayoutEffect(() => {
    if (!open) return;

    let cancelled = false;
    let raf = 0;
    let resizeObserver: ResizeObserver | undefined;
    let mutationObserver: MutationObserver | undefined;
    const observed = new Set<HTMLElement>();

    const sync = () => {
      const popup = popupRef.current;
      if (!popup || cancelled) return;
      const menus = [...popup.querySelectorAll<HTMLElement>(MENU_SELECTOR)];
      const next = menus.map((menu) => menu.offsetWidth);
      setColumnWidths((prev) => (sameWidths(prev, next) ? prev : next));

      const nextMenus = new Set(menus);
      for (const menu of observed) {
        if (nextMenus.has(menu)) continue;
        resizeObserver?.unobserve(menu);
        observed.delete(menu);
      }
      for (const menu of menus) {
        if (observed.has(menu)) continue;
        // 先记入集合：observe 可能立刻回调，避免同一节点被再次绑定
        observed.add(menu);
        resizeObserver?.observe(menu);
      }
    };

    const attach = () => {
      const popup = popupRef.current;
      if (!popup) {
        raf = requestAnimationFrame(attach);
        return;
      }
      resizeObserver = new ResizeObserver(sync);
      mutationObserver = new MutationObserver(sync);
      mutationObserver.observe(popup, { childList: true, subtree: true });
      sync();
    };

    attach();

    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
      resizeObserver?.disconnect();
      mutationObserver?.disconnect();
    };
  }, [open]);

  return { popupRef, columnWidths: open ? columnWidths : [] };
}
