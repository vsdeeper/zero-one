import type { ReactNode } from 'react';

export type TurnFoldProps = {
  startedAt: number;
  endedAt: number | null;
  streaming: boolean;
  /** 本轮被取消、退出或还原时中断，标题显示已中断 */
  interrupted?: boolean;
  /** 没有可收起的过程内容时，标题只显示用时，不提供折叠 */
  collapsible: boolean;
  /** 答复正文已经开始输出，外层过程可以自动收起 */
  answerStarted?: boolean;
  /** 等待审批时强制展开，用户不能折叠 */
  forceExpanded?: boolean;
  children: (expanded: boolean, markManualExpand: () => void) => ReactNode;
};

/** 外层过程折叠的展开状态与用户操作 */
export type TurnFoldExpandState = {
  expanded: boolean;
  toggle: () => void;
  /** 用户展开了外层标题，或展开了其中的思考、工具调用 */
  markManualExpand: () => void;
};

/** 用户对过程折叠的手动选择；未点过则为空，交给自动展开收起 */
export type TurnFoldUserChoice = 'expanded' | 'collapsed' | null;
