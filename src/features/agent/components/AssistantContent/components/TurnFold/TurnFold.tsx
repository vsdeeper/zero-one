import { DownOutlined } from '@ant-design/icons';
import { Flex } from 'antd';
import { useState, type ReactNode } from 'react';
import { formatTurnTitle } from '../../../../utils';
import { useNow } from './hooks/use-now';
import styles from './TurnFold.module.css';

type TurnFoldProps = {
  startedAt: number;
  endedAt: number | null;
  streaming: boolean;
  children: (expanded: boolean) => ReactNode;
};

/** 本轮过程折叠：标题记录总用时，展开状态交给内容区决定展示哪些段 */
export default function TurnFold({ startedAt, endedAt, streaming, children }: TurnFoldProps) {
  const [expanded, setExpanded] = useState(true);
  const now = useNow(streaming);
  const title = formatTurnTitle(startedAt, endedAt, now);

  return (
    <Flex vertical gap={12} className={styles.fold}>
      <button
        type="button"
        className={styles.header}
        aria-expanded={expanded}
        aria-label={title}
        onClick={() => {
          setExpanded((current) => !current);
        }}
      >
        <Flex align="center" gap={4}>
          <span>{title}</span>
          <DownOutlined aria-hidden rotate={expanded ? 0 : -90} />
        </Flex>
      </button>
      {children(expanded)}
    </Flex>
  );
}
