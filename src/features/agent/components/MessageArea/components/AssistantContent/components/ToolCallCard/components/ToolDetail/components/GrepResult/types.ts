import type { ToolGrepContent } from '../../../../types';

export type GrepResultProps = {
  search: ToolGrepContent;
  workspaceRoot?: string;
  /** 放进审批卡时不再套一层结果卡片 */
  plain?: boolean;
};

export type GrepListRow = {
  key: string;
  path: string;
  openPath?: string;
  totalMatches: number;
  lineWidth: string;
  line: number;
  text: string;
};
