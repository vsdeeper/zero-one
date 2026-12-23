import { Space } from 'antd';
import styles from './DurationText.module.css';
import type { DurationTextProps } from './types';

/** 外层用时、思考和工具调用标题后的耗时，统一使用弱化样式，并用 Space 排列数值与单位 */
export default function DurationText({ duration, unit }: DurationTextProps) {
  return (
    <Space size={2} className={styles.duration}>
      <span>{duration}</span>
      <span>{unit}</span>
    </Space>
  );
}
