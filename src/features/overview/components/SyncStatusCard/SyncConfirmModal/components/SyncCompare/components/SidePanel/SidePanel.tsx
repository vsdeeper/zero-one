import { Flex, Tag, Tooltip, Typography } from 'antd';
import { formatDateTime, formatRelativeTime } from '@/utils/datetime';
import { EMPTY_TEXT } from '../../../../../constants';
import styles from './SidePanel.module.css';
import type { Props } from './types';

/** 对比的一侧：标签、时间与相对时间，有改动的一侧带标记，将被覆盖时转为警告态 */
export default function SidePanel({ label, time, tag, warning }: Props) {
  return (
    <Flex
      vertical
      gap="var(--app-margin-xxs)"
      className={`${styles.panel} ${warning ? styles.panelWarning : ''}`}
    >
      <Flex align="center" justify="space-between" gap="var(--app-margin-xs)">
        <Typography.Text type="secondary" className={styles.small}>
          {label}
        </Typography.Text>
        {tag ? (
          <Tooltip title={warning}>
            <Tag color={warning ? 'warning' : 'processing'}>{tag}</Tag>
          </Tooltip>
        ) : null}
      </Flex>
      <Typography.Text strong>{time != null ? formatDateTime(time) : EMPTY_TEXT}</Typography.Text>
      {time != null ? (
        <Typography.Text type="secondary" className={styles.small}>
          {formatRelativeTime(time)}
        </Typography.Text>
      ) : null}
    </Flex>
  );
}
