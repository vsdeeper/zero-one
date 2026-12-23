/** 工具卡片上显示的中文名称；发给模型的工具标识保持英文 */
export const TOOL_DISPLAY_NAMES: Record<string, string> = {
  read_file: '读取文件',
  list_dir: '读取目录',
  glob: '查找文件',
  grep: '搜索内容',
};

/** 工具参数名在卡片上显示的中文名称 */
export const TOOL_ARGUMENT_LABELS: Record<string, string> = {
  path: '路径',
  pattern: '匹配模式',
  start_line: '起始行',
  end_line: '结束行',
  glob: '文件过滤',
  case_insensitive: '忽略大小写',
};

/** 按工具区分含义不同的参数名 */
export const TOOL_ARGUMENT_LABELS_BY_TOOL: Record<string, Record<string, string>> = {
  grep: { pattern: '正则表达式' },
  glob: { pattern: '文件名模式' },
};
