import { FolderOutlined, QuestionCircleOutlined } from '@ant-design/icons';
import { Flex, Tooltip, Typography } from 'antd';
import styles from './ModalTitle.module.css';

type Props = {
  title: string;
  /** 操作影响说明，悬停问号查看 */
  hint: string;
  remoteDir?: string;
};

/** 弹窗标题：标题 + 问号（操作影响说明），下方一行云盘目录副信息 */
export default function ModalTitle({ title, hint, remoteDir }: Props) {
  return (
    <Flex vertical gap={2}>
      <Flex align="center" gap={6}>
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
