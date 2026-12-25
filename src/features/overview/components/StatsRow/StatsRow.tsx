import { Card, Col, Row } from 'antd';
import { STATS_ITEMS, STATS_TITLE } from '../../constants';
import styles from './StatsRow.module.css';

/** 工作台统计数据区 */
export default function StatsRow() {
  return (
    <section className={styles.section}>
      <h3 className={styles.heading}>{STATS_TITLE}</h3>
      <Row gutter={['var(--app-margin)', 'var(--app-margin)']}>
        {STATS_ITEMS.map(({ key, label, value, Icon }) => (
          <Col key={key} xs={24} sm={8}>
            <Card>
              <div className={styles.inner}>
                <span className={styles.icon}>
                  <Icon />
                </span>
                <div>
                  <div className={styles.value}>{value}</div>
                  <div className={styles.label}>{label}</div>
                </div>
              </div>
            </Card>
          </Col>
        ))}
      </Row>
    </section>
  );
}
