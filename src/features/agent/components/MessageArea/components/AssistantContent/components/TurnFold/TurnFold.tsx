import { DownOutlined } from '@ant-design/icons';
import { Flex } from 'antd';
import { useNow } from '../../hooks/use-now';
import DurationText from '../DurationText';
import { useTurnFoldExpanded } from './hooks/use-turn-fold-expanded';
import type { TurnFoldProps } from './types';
import { formatTurnStatus, formatTurnTitle, getTurnDuration } from './utils';
import styles from './TurnFold.module.css';

/** 本轮过程折叠：标题记录总用时，展开状态交给内容区决定展示哪些段 */
export default function TurnFold({
  startedAt,
  endedAt,
  streaming,
  interrupted = false,
  collapsible,
  answerStarted = false,
  forceExpanded = false,
  children,
}: TurnFoldProps) {
  const { expanded, toggle, markManualExpand } = useTurnFoldExpanded(answerStarted, forceExpanded);
  const now = useNow(streaming);
  const title = formatTurnTitle(startedAt, endedAt, now, interrupted);
  const label = (
    <>
      <span>{formatTurnStatus(endedAt, interrupted)}</span>{' '}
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
          onClick={toggle}
        >
          <Flex component="span" align="center" gap="var(--app-margin-xxs)">
            {label}
            <DownOutlined aria-hidden rotate={expanded ? 0 : -90} />
          </Flex>
        </button>
      ) : (
        <Flex component="span" align="center" gap="var(--app-margin-xxs)" className={styles.plain}>
          {label}
        </Flex>
      )}
      {children(collapsible ? expanded : true, markManualExpand)}
    </Flex>
  );
}
