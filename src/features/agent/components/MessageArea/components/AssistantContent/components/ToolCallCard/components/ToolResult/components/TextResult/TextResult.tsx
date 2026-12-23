import { Card } from 'antd';
import ToolText from '../../../ToolText';
import { useAutoHideScrollbar } from '../../../../../../hooks/use-auto-hide-scrollbar';
import { useCardBodyRef } from '../../../../../../hooks/use-card-body-ref';
import { useToolResultBodyHeight } from '../../../../../../hooks/use-tool-result-body-height';
import styles from './TextResult.module.css';
import type { TextResultProps } from './types';

/** 失败原因、空结果等原文，超出卡片高度时由 Card body 自己滚动 */
export default function TextResult({ segments, workspaceRoot }: TextResultProps) {
  const bodyHeight = useToolResultBodyHeight();
  const scrollbar = useAutoHideScrollbar();
  const cardRef = useCardBodyRef(bodyHeight.ref, scrollbar);

  return (
    <Card
      ref={cardRef}
      size="small"
      style={{ width: '100%' }}
      classNames={{
        body: scrollbar.visible ? `${styles.body} ${styles.visible}` : styles.body,
      }}
      styles={{
        body: {
          overflow: 'auto',
          ...(bodyHeight.height != null ? { maxHeight: bodyHeight.height } : {}),
        },
      }}
    >
      <ToolText segments={segments} workspaceRoot={workspaceRoot} />
    </Card>
  );
}
