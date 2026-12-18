import { Typography } from 'antd';
import FeatureCards from './components/FeatureCards';
import StatsRow from './components/StatsRow';
import SyncStatusCard from './components/SyncStatusCard';
import { WELCOME_TEXT } from './constants';
import styles from './OverviewPage.module.css';

/** 工作台首页：欢迎语 + 特性卡片 + 统计 + 同步 */
export default function OverviewPage() {
  return (
    <div className={styles.page}>
      <Typography.Paragraph type="secondary" className={styles.welcome}>
        {WELCOME_TEXT}
      </Typography.Paragraph>
      <FeatureCards />
      <StatsRow />
      <SyncStatusCard />
    </div>
  );
}
