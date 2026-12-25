import { Card, Col, Row } from 'antd';
import { FEATURE_CARDS } from '../../constants';
import styles from './FeatureCards.module.css';

/** 工作台特性卡片组 */
export default function FeatureCards() {
  return (
    <Row gutter={['var(--app-margin)', 'var(--app-margin)']}>
      {FEATURE_CARDS.map(({ key, title, description, Icon }) => (
        <Col key={key} xs={24} sm={12} md={8}>
          <Card className={styles.card}>
            <span className={styles.icon}>
              <Icon />
            </span>
            <div className={styles.title}>{title}</div>
            <div className={styles.description}>{description}</div>
          </Card>
        </Col>
      ))}
    </Row>
  );
}
