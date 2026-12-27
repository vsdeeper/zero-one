import { Button, Flex } from 'antd';
import styles from './PlanTabs.module.css';
import type { PlanTabsProps } from './types';

/** 计划视图标签栏：有当前计划时才占位，按钮只控制计划卡显隐。 */
export default function PlanTabs({ hasPlan, visible, onToggle }: PlanTabsProps) {
  if (!hasPlan) return null;

  return (
    <Flex align="center" gap="small" className={styles.bar}>
      <Button
        size="small"
        shape="round"
        color="default"
        variant="filled"
        aria-pressed={visible}
        autoInsertSpace={false}
        onClick={onToggle}
      >
        计划
      </Button>
    </Flex>
  );
}
