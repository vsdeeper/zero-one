import FileRender from '../../../FileRender';
import PathResult from './components/PathResult';
import TextResult from './components/TextResult';
import type { ToolResultProps } from './types';

/** 工具返回结果：路径类结果用列表逐条展示，文件内容按文件格式高亮，其余按原文展示 */
export default function ToolResult({ content, workspaceRoot }: ToolResultProps) {
  if (content.items.length > 0) {
    return <PathResult items={content.items} workspaceRoot={workspaceRoot} />;
  }
  if (content.file) {
    return <FileRender file={content.file} maxHeight autoHideScrollbar />;
  }
  if (content.text != null) {
    return <TextResult segments={content.text} workspaceRoot={workspaceRoot} />;
  }
  return null;
}
