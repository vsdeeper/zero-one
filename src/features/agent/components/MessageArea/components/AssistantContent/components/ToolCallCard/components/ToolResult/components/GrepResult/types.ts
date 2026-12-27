import type { ToolGrepContent } from '../../../../types';

export type GrepResultProps = {
  search: ToolGrepContent;
  workspaceRoot?: string;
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

export type SlicedGrepRows = {
  rows: GrepListRow[];
  remaining: number;
};
