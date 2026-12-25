import { FolderOutlined, QuestionCircleOutlined } from '@ant-design/icons';
import { Flex, Tooltip, Typography } from 'antd';
import styles from './ModalTitle.module.css';
import type { Props } from './types';

/** 弹窗标题：标题 + 问号（操作影响说明），下方一行云盘目录副信息 */
export default function ModalTitle({ title, hint, remoteDir }: Props) {
  return (
    <Flex vertical gap="var(--app-margin-xxs)">
      <Flex align="center" gap="var(--app-margin-xs)">
        {title}
        <Tooltip title={hint}>
          <QuestionCircleOutlined className={styles.hint} />
        </Tooltip>
      </Flex>
      {remoteDir ? (
        <Typography.Text type="secondary" className={styles.path} ellipsis={{ tooltip: remoteDir }}>
          <FolderOutlined /> {remoteDir}
        </Typography.Text>
      ) : null}
    </Flex>
  );
}
