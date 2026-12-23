import type { ChatPart } from '../../../../../../types';

export type ToolCallCardProps = {
  part: ChatPart;
};

/** 工具卡片中的一段文字；正则表达式、文件名模式用代码样式与普通文字区分 */
export type ToolTextSegment = {
  text: string;
  tagged?: boolean;
  /** 点击后用系统默认程序打开的绝对路径 */
  openPath?: string;
};

/** 读取文件成功返回的内容，去掉输出中自带的行号前缀后交给文件视图 */
export type ToolFileContent = {
  /** 文件路径，用于按扩展名识别语法 */
  name: string;
  contents: string;
  /** 内容第一行在原文件中的行号 */
  startingLine: number;
};

/** 工具卡片展开内容：说明文字、路径类列表、文件内容，以及按原文保留的文本 */
export type ToolContent = {
  summary: ToolTextSegment[];
  /** 用 Listy 逐条展示的目录、查找和搜索结果 */
  items: ToolTextSegment[][];
  /** 读取文件成功返回的文件内容 */
  file?: ToolFileContent;
  /** 失败原因、空结果提示等按原文展示的文本 */
  text?: ToolTextSegment[];
};
