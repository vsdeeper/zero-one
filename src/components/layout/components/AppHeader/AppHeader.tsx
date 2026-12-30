import { Flex, Layout, Typography } from 'antd';
import styles from './AppHeader.module.css';
import type { AppHeaderProps } from './types';

/** 内容区固定页头：只展示当前菜单标题 */
export default function AppHeader({ title }: AppHeaderProps) {
  return (
    <Layout.Header className={styles.header}>
      <Flex align="center" className={styles.inner}>
        {title ? <Typography.Text ellipsis>{title}</Typography.Text> : null}
      </Flex>
    </Layout.Header>
  );
}
