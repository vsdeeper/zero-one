import ToolText from '../../../ToolText';
import { useAutoHideScrollbar } from '../../../../../../hooks/use-auto-hide-scrollbar';
import { useToolResultBodyHeight } from '../../../../../../hooks/use-tool-result-body-height';
import styles from './TextResult.module.css';
import type { TextResultProps } from './types';

/** 失败原因、空结果等原文：直接显示文字，超出高度时在本区域内滚动 */
export default function TextResult({ segments, workspaceRoot }: TextResultProps) {
  const bodyHeight = useToolResultBodyHeight();
  const scrollbar = useAutoHideScrollbar();

  return (
    <div
      ref={bodyHeight.ref}
      className={scrollbar.visible ? `${styles.body} ${styles.visible}` : styles.body}
      style={bodyHeight.height != null ? { maxHeight: bodyHeight.height } : undefined}
      onScroll={scrollbar.onScroll}
      onMouseEnter={scrollbar.onMouseEnter}
      onMouseLeave={scrollbar.onMouseLeave}
    >
      <ToolText segments={segments} workspaceRoot={workspaceRoot} />
    </div>
  );
}
