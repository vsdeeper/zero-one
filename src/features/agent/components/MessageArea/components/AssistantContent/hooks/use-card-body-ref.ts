import { useCallback, useRef } from 'react';

type CardBodyHandlers = {
  onScroll: () => void;
  onMouseEnter: () => void;
  onMouseLeave: () => void;
};

/** 测高挂在 Card 根节点；滚动和悬停绑到 body，因为 scroll 不会冒泡到卡片根节点 */
export function useCardBodyRef(
  onCard: (node: HTMLDivElement | null) => void,
  handlers?: CardBodyHandlers,
) {
  const detachRef = useRef<(() => void) | undefined>(undefined);
  const onScroll = handlers?.onScroll;
  const onMouseEnter = handlers?.onMouseEnter;
  const onMouseLeave = handlers?.onMouseLeave;

  return useCallback(
    (node: HTMLDivElement | null) => {
      detachRef.current?.();
      detachRef.current = undefined;
      onCard(node);
      if (!node || !onScroll || !onMouseEnter || !onMouseLeave) return;
      const body = node.querySelector<HTMLElement>('.ant-card-body');
      if (!body) return;
      const handleScroll = () => onScroll();
      const handleMouseEnter = () => onMouseEnter();
      const handleMouseLeave = () => onMouseLeave();
      body.addEventListener('scroll', handleScroll);
      body.addEventListener('mouseenter', handleMouseEnter);
      body.addEventListener('mouseleave', handleMouseLeave);
      detachRef.current = () => {
        body.removeEventListener('scroll', handleScroll);
        body.removeEventListener('mouseenter', handleMouseEnter);
        body.removeEventListener('mouseleave', handleMouseLeave);
      };
    },
    [onCard, onMouseEnter, onMouseLeave, onScroll],
  );
}
