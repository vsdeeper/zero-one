import { Flex, Tag, Tooltip, Typography } from 'antd';
import { formatDateTime, formatRelativeTime } from '@/utils/datetime';
import { EMPTY_TEXT } from '../../../../../constants';
import styles from './SidePanel.module.css';

type Props = {
  label: string;
  time?: Date | string | null;
  /** 上次同步后有改动时的标记文案 */
  tag?: string | null;
  /** 有改动的数据将被覆盖时的提示，悬停标记查看 */
  warning?: string | null;
};

/** 对比的一侧：标签、时间与相对时间，有改动的一侧带标记，将被覆盖时转为警告态 */
export default function SidePanel({ label, time, tag, warning }: Props) {
  return (
    <Flex vertical gap={4} className={`${styles.panel} ${warning ? styles.panelWarning : ''}`}>
      <Flex align="center" justify="space-between" gap={8}>
        <Typography.Text type="secondary" className={styles.small}>
          {label}
        </Typography.Text>
        {tag ? (
          <Tooltip title={warning}>
            <Tag color={warning ? 'warning' : 'processing'}>{tag}</Tag>
          </Tooltip>
        ) : null}
      </Flex>
      <Typography.Text strong>{time ? formatDateTime(time) : EMPTY_TEXT}</Typography.Text>
      {time ? (
        <Typography.Text type="secondary" className={styles.small}>
          {formatRelativeTime(time)}
        </Typography.Text>
      ) : null}
    </Flex>
  );
}
