import { DownOutlined } from '@ant-design/icons';
import { Flex } from 'antd';
import { useState } from 'react';
import { useNow } from '../../hooks/use-now';
import DurationText from '../DurationText';
import type { TurnFoldProps } from './types';
import { formatTurnStatus, formatTurnTitle, getTurnDuration } from './utils';
import styles from './TurnFold.module.css';

/** 本轮过程折叠：标题记录总用时，展开状态交给内容区决定展示哪些段 */
export default function TurnFold({
  startedAt,
  endedAt,
  streaming,
  collapsible,
  children,
}: TurnFoldProps) {
  const [expanded, setExpanded] = useState(true);
  const now = useNow(streaming);
  const title = formatTurnTitle(startedAt, endedAt, now);
  const label = (
    <>
      <span>{formatTurnStatus(endedAt)}</span>{' '}
      <DurationText {...getTurnDuration(startedAt, endedAt, now)} />
    </>
  );

  return (
    <Flex vertical gap="var(--app-margin-sm)" className={styles.fold}>
      {collapsible ? (
        <button
          type="button"
          className={styles.header}
          aria-expanded={expanded}
          aria-label={title}
          onClick={() => {
            setExpanded((current) => !current);
          }}
        >
          <Flex align="center" gap="var(--app-margin-xxs)">
            <span>{label}</span>
            <DownOutlined aria-hidden rotate={expanded ? 0 : -90} />
          </Flex>
        </button>
      ) : (
        <span className={styles.plain}>{label}</span>
      )}
      {children(collapsible ? expanded : true)}
    </Flex>
  );
}
