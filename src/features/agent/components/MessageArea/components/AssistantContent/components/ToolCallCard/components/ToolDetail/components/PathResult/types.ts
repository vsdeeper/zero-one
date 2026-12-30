import type { ToolTextSegment } from '../../../../types';

export type PathResultProps = {
  items: ToolTextSegment[][];
  workspaceRoot?: string;
  /** 放进审批卡时不再套一层结果卡片 */
  plain?: boolean;
};
