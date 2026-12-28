import { MinusOutlined } from '@ant-design/icons';
import { Button, Card, Flex, Typography } from 'antd';
import styles from './PlanCards.module.css';
import type { PlanCardsProps } from './types';

/** M3 的计划卡：只展示元数据，正文由系统默认程序打开。 */
export default function PlanCards({
  plan,
  runningMode,
  executingPlanId,
  running,
  onOpen,
  onExecute,
  onHide,
}: PlanCardsProps) {
  if (!plan || plan.status === 'completed' || plan.status === 'discarded') return null;
  const building =
    running &&
    (runningMode === 'plan' ||
      executingPlanId === plan.id ||
      (runningMode === 'execute' && plan.status === 'running'));
  const actionLabel = building ? '构建中' : '执行';

  return (
    <Flex vertical gap="small" className={styles.list}>
      <Card key={plan.id} size="small" className={styles.card}>
        <Flex vertical gap="small">
          <Flex align="center" justify="space-between" gap="small">
            <Typography.Text strong ellipsis={{ tooltip: plan.title }}>
              {plan.title}
            </Typography.Text>
            <Button
              type="text"
              size="small"
              shape="circle"
              icon={<MinusOutlined />}
              aria-label="隐藏计划"
              onClick={onHide}
            />
          </Flex>
          {plan.summary && (
            <Typography.Paragraph className={styles.summary}>{plan.summary}</Typography.Paragraph>
          )}
          {plan.progress && (
            <Typography.Text type="secondary">
              进度 {plan.progress.done} / {plan.progress.total}
            </Typography.Text>
          )}
          {!plan.bodyAvailable && (
            <Typography.Text type="warning">计划正文仅保存在创建它的设备上</Typography.Text>
          )}
          <Flex justify="flex-end" gap="small">
            <Button
              variant="filled"
              aria-label="查看"
              shape="round"
              disabled={!plan.bodyAvailable}
              onClick={() => onOpen(plan.id)}
            >
              查看
            </Button>
            <Button
              type="primary"
              aria-label={actionLabel}
              shape="round"
              loading={building}
              disabled={building || running || plan.status !== 'pending' || !plan.bodyAvailable}
              onClick={() => {
                if (plan.status === 'pending') onExecute(plan.id);
              }}
            >
              {actionLabel}
            </Button>
          </Flex>
        </Flex>
      </Card>
    </Flex>
  );
}
