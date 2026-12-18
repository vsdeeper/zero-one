import type { ComponentType } from 'react';

/** 工作台特性卡片数据 */
export type FeatureCardItem = {
  key: string;
  title: string;
  description: string;
  Icon: ComponentType;
};

/** 统计数据项 */
export type StatItem = {
  key: string;
  label: string;
  value: string;
  Icon: ComponentType;
};
