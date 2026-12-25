import { Flex } from 'antd';
import { APP_NAME } from '@/constants/app';
import logo from './logo.png';
import styles from './AppBrand.module.css';

/** 侧边栏顶部品牌区：logo + 应用名 */
export default function AppBrand() {
  return (
    <Flex align="center" gap="var(--app-margin-xs)" className={styles.brand}>
      <img src={logo} alt="" className={styles.logo} />
      <span className={styles.name}>{APP_NAME}</span>
    </Flex>
  );
}
