import { Flex } from 'antd';
import styles from './DurationText.module.css';
import type { DurationTextProps } from './types';

/** 外层用时、思考和工具调用标题后的耗时，统一使用弱化样式 */
export default function DurationText({ duration, unit }: DurationTextProps) {
  return (
    <Flex component="span" align="baseline" gap="var(--app-margin-xxs)" className={styles.duration}>
      <span>{duration}</span>
      <span>{unit}</span>
    </Flex>
  );
}
