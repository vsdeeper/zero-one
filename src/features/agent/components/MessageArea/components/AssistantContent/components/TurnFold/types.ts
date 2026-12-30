import type { ReactNode } from 'react';

export type TurnFoldProps = {
  startedAt: number;
  endedAt: number | null;
  streaming: boolean;
  /** 没有可收起的过程内容时，标题只显示用时，不提供折叠 */
  collapsible: boolean;
  /** 等待审批时强制展开，用户不能折叠 */
  forceExpanded?: boolean;
  children: (expanded: boolean) => ReactNode;
};
