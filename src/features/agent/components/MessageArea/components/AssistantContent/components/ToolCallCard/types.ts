import type { ApprovalDecision } from '@/lib/api';
import type { ChatPart } from '../../../../../../types';

/** 提交某个工具调用的审批决定 */
export type ApproveHandler = (callId: string, decision: ApprovalDecision) => Promise<void>;

export type ToolCallCardProps = {
  part: ChatPart;
  onApprove: ApproveHandler;
  /** 用户展开这张卡片时通知外层过程，避免随后被自动收起 */
  onManualExpand?: () => void;
};

/** 工具卡片中的一段文字；正则表达式、文件名模式用代码样式与普通文字区分 */
export type ToolTextSegment = {
  text: string;
  tagged?: boolean;
  /** grep 匹配到的正文片段 */
  highlight?: boolean;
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

/** 编辑文件前后的替换片段，按 diff 展示 */
export type ToolFileDiff = {
  /** 文件路径，用于按扩展名识别语法 */
  name: string;
  oldContents: string;
  newContents: string;
};

export type ToolGrepMatch = {
  line: number;
  text: string;
};

export type ToolGrepGroup = {
  path: string;
  openPath?: string;
  matches: ToolGrepMatch[];
};

/** grep 的结构化结果；模型仍然接收原始的 path:line:content 文本。 */
export type ToolGrepContent = {
  pattern?: string;
  caseInsensitive: boolean;
  groups: ToolGrepGroup[];
  /** 无法按 path:line:content 拆分的行，例如搜索错误。 */
  unparsed: string[];
};

/** 工具卡片展开内容：说明文字、路径类列表、文件内容或 diff，以及按原文保留的文本 */
export type ToolContent = {
  summary: ToolTextSegment[];
  /** 用 Listy 逐条展示的目录和查找结果 */
  items: ToolTextSegment[][];
  /** grep 分组后的结构化搜索结果 */
  grep?: ToolGrepContent;
  /** 读取文件成功返回的文件内容 */
  file?: ToolFileContent;
  /** 编辑文件成功后的替换 diff */
  diff?: ToolFileDiff;
  /** 失败原因、空结果提示等按原文展示的文本 */
  text?: ToolTextSegment[];
};
