import { Flex, Typography } from 'antd';
import styles from './ApprovalRisks.module.css';
import type { ApprovalRisksProps } from './types';

/** 应用生成的审批风险提示；没有命中时不显示 */
export default function ApprovalRisks({ risks }: ApprovalRisksProps) {
  if (risks.length === 0) return null;
  return (
    <Flex vertical gap="var(--app-margin-xxs)">
      {risks.map((risk) => (
        <Typography.Text key={risk} type="warning" className={styles.risk}>
          {risk}
        </Typography.Text>
      ))}
    </Flex>
  );
}
