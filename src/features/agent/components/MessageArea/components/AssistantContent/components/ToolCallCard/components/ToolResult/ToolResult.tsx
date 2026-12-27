import FileRender from '../../../FileRender';
import GrepResult from './components/GrepResult';
import PathResult from './components/PathResult';
import TextResult from './components/TextResult';
import type { ToolResultProps } from './types';

/** 工具结果按工具名选择展示组件；失败和空结果统一回退到文本说明。 */
export default function ToolResult({ toolName, content, workspaceRoot }: ToolResultProps) {
  const fallback =
    content.text != null ? (
      <TextResult segments={content.text} workspaceRoot={workspaceRoot} />
    ) : null;

  switch (toolName) {
    case 'grep':
      return content.grep ? (
        <GrepResult search={content.grep} workspaceRoot={workspaceRoot} />
      ) : (
        fallback
      );
    case 'list_dir':
    case 'glob':
      return content.items.length > 0 ? (
        <PathResult items={content.items} workspaceRoot={workspaceRoot} />
      ) : (
        fallback
      );
    case 'read_file':
    case 'write_file':
      return content.file ? (
        <FileRender file={content.file} maxHeight autoHideScrollbar />
      ) : (
        fallback
      );
    case 'edit_file':
      return content.diff ? (
        <FileRender diff={content.diff} maxHeight autoHideScrollbar />
      ) : (
        fallback
      );
    default:
      return fallback;
  }
}
