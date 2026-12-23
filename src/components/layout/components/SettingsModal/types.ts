import type { ReactNode } from 'react';

/** 设置分组中的一行：左侧标签（可带问号说明），右侧控件 */
export type SettingsRow = {
  key: string;
  label: string;
  /** 标签旁问号悬停说明 */
  tooltip?: string;
  control: ReactNode;
};

/** 设置弹窗左侧导航 */
export type SettingsNavKey = 'general' | 'models';

export type SettingsModalProps = {
  open: boolean;
  onClose: () => void;
};
