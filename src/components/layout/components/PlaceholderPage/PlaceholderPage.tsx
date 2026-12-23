import { Empty } from 'antd';
import styles from './PlaceholderPage.module.css';
import type { PlaceholderPageProps } from './types';

/** 未接入真实业务的静态占位页 */
export default function PlaceholderPage({ title = '页面建设中' }: PlaceholderPageProps) {
  return (
    <div className={styles.page}>
      <Empty description={title} />
    </div>
  );
}
