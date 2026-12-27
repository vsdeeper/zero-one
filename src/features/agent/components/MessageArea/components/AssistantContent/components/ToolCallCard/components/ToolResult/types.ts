import type { ToolContent } from '../../types';

export type ToolResultProps = {
  toolName?: string;
  content: ToolContent;
  workspaceRoot?: string;
};
