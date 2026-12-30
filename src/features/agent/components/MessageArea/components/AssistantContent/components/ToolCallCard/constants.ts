/** 工具卡片上显示的中文名称；发给模型的工具标识保持英文 */
export const TOOL_DISPLAY_NAMES: Record<string, string> = {
  read_file: '读取文件',
  list_dir: '读取目录',
  glob: '查找文件',
  grep: '搜索内容',
  edit_file: '编辑文件',
  write_file: '写入文件',
  run_shell: '执行命令',
  ask_question: '提问',
  submit_plan: '提交计划',
  discard_plan: '撤销计划',
  start_plan: '开始执行计划',
  update_plan_step: '更新待办',
};

/** 执行命令审批时固定附带的权限说明 */
export const SHELL_PERMISSION_NOTICE = '以当前账号权限运行命令';

/** 后端在结果末尾追加的截断提示前缀，与 tools/mod.rs 保持一致 */
export const TRUNCATED_RESULT_PREFIX = '[结果已截断] ';

/** 待办状态在卡片上显示的中文名称 */
export const PLAN_STEP_STATUS_LABELS: Record<string, string> = {
  pending: '待处理',
  in_progress: '进行中',
  done: '已完成',
  skipped: '已跳过',
};

/** 工具参数名在卡片上显示的中文名称 */
export const TOOL_ARGUMENT_LABELS: Record<string, string> = {
  path: '路径',
  pattern: '匹配模式',
  start_line: '起始行',
  end_line: '结束行',
  glob: '文件过滤',
  case_insensitive: '忽略大小写',
  content: '内容',
  old_text: '原文本',
  new_text: '新文本',
  title: '标题',
  summary: '摘要',
  command: '命令',
  timeout_seconds: '最长运行秒数',
};

/** 按工具区分含义不同的参数名 */
export const TOOL_ARGUMENT_LABELS_BY_TOOL: Record<string, Record<string, string>> = {
  grep: { pattern: '正则表达式' },
  glob: { pattern: '文件名模式' },
};
