import type { ApprovalDto } from '@/lib/api';
import type { ChatPart } from '../../../../../../types';
import {
  PLAN_STEP_STATUS_LABELS,
  SHELL_PERMISSION_NOTICE,
  TOOL_ARGUMENT_LABELS,
  TOOL_ARGUMENT_LABELS_BY_TOOL,
  TOOL_DISPLAY_NAMES,
  TRUNCATED_RESULT_PREFIX,
} from './constants';
import type {
  ToolContent,
  ToolFileContent,
  ToolGrepContent,
  ToolGrepGroup,
  ToolTextSegment,
} from './types';

/** 提问仍在等用户在提问卡上作答；改用消息回复后不再视为等待 */
export function isQuestionWaiting(part: ChatPart): boolean {
  return (
    part.name === 'ask_question' &&
    (part.toolStatus ?? 'loading') === 'loading' &&
    !part.questionEndedByMessage
  );
}

/** 工具调用是否处于需要计时的执行阶段；等待审批和未获批准的调用不计时 */
export function isToolTiming(part: ChatPart): boolean {
  if (part.startedAt <= 0) return false;
  if (part.approval) return part.approvalStatus === 'allowed';
  // 命令都要先审批，审批到达前还没有开始执行
  return !(part.name === 'run_shell' && part.endedAt == null);
}

/** 工具卡片标题上的中文名称；未收录的工具显示原名，缺少名称时显示「工具」 */
export function displayName(name: string | undefined): string {
  if (!name) return '工具';
  return TOOL_DISPLAY_NAMES[name] ?? name;
}

function formatValue(value: unknown): string {
  if (typeof value === 'boolean') return value ? '是' : '否';
  if (typeof value === 'string') return value;
  if (value == null) return '';
  if (typeof value === 'number') return String(value);
  return JSON.stringify(value);
}

function parseArguments(args: string | undefined): Record<string, unknown> | undefined {
  if (!args?.trim()) return {};
  try {
    const parsed: unknown = JSON.parse(args);
    if (parsed == null || typeof parsed !== 'object' || Array.isArray(parsed)) return undefined;
    return parsed as Record<string, unknown>;
  } catch {
    return undefined;
  }
}

/** 把工具参数显示为「中文名称：值」，路径中的反斜杠按原样显示 */
export function formatArguments(
  args: string | undefined,
  toolName: string | undefined,
  workspaceRoot?: string,
): string {
  if (!args?.trim()) return '无';
  const parsed = parseArguments(args);
  if (!parsed) return args;
  const entries = Object.entries(parsed);
  const toolLabels = toolName ? TOOL_ARGUMENT_LABELS_BY_TOOL[toolName] : undefined;
  const lines = entries.map(([key, value]) => {
    const label = toolLabels?.[key] ?? TOOL_ARGUMENT_LABELS[key] ?? key;
    const text = formatValue(value);
    return `${label}：${key === 'path' ? cleanDisplayPath(text) : text}`;
  });
  // 这几个工具省略 path 时从工作区根目录开始
  if (
    toolName &&
    ['list_dir', 'glob', 'grep'].includes(toolName) &&
    !entries.some(([key]) => key === 'path')
  ) {
    lines.push(`路径：${workspaceRoot || '工作区根目录'}`);
  }
  return lines.length > 0 ? lines.join('\n') : '无';
}

function textArg(args: Record<string, unknown>, key: string): string | undefined {
  const value = args[key];
  if (value == null || value === '') return undefined;
  return formatValue(value);
}

/** 写文件和计划参数允许空字符串，不能按「未填写」处理 */
function rawTextArg(args: Record<string, unknown>, key: string): string | undefined {
  const value = args[key];
  return typeof value === 'string' ? value : undefined;
}

/** 去掉 Windows 规范化产生的扩展长度前缀，避免界面和链接目标暴露 `\\?\` */
function cleanDisplayPath(path: string): string {
  if (path.startsWith('\\\\?\\UNC\\')) return `\\\\${path.slice(8)}`;
  if (path.startsWith('\\\\?\\')) return path.slice(4);
  return path;
}

function isAbsolutePath(path: string): boolean {
  const cleaned = cleanDisplayPath(path);
  return /^[a-zA-Z]:[\\/]/.test(cleaned) || cleaned.startsWith('\\\\') || cleaned.startsWith('/');
}

function pathKey(path: string): string {
  const cleaned = cleanDisplayPath(path);
  const trimmed = cleaned.replace(/[\\/]+$/, '') || cleaned;
  const unified = trimmed.replace(/\\/g, '/');
  return /^[a-zA-Z]:/.test(unified) || unified.startsWith('//') ? unified.toLowerCase() : unified;
}

/** 路径是否等于工作区根或位于其内；盘符与 UNC 忽略大小写 */
function isSameOrWithin(path: string, root: string): boolean {
  const child = pathKey(path);
  const parent = pathKey(root);
  return child === parent || child.startsWith(parent.endsWith('/') ? parent : `${parent}/`);
}

function splitPath(path: string): string[] {
  return path.split(/[\\/]+/).filter((segment) => segment.length > 0);
}

/** 把省略的路径或相对路径换成词法规范化后的实际路径，`..` 可以升到工作区根之上 */
function resolveDisplayPath(path: string | undefined, workspaceRoot: string | undefined): string {
  const requested = cleanDisplayPath(path?.trim() ?? '');
  if (!workspaceRoot) return requested || '工作区根目录';
  if (requested && isAbsolutePath(requested)) return requested;

  const workspaceRootValue = cleanDisplayPath(workspaceRoot);
  const separator = workspaceRootValue.includes('\\') ? '\\' : '/';
  const root = workspaceRootValue.replace(/[\\/]+$/, '') || workspaceRootValue;
  const drive = /^[a-zA-Z]:/.exec(root)?.[0];
  const unc = root.startsWith('\\\\') || root.startsWith('//');
  const unixAbs = root.startsWith('/');
  const stack: string[] = [];
  const rootParts = splitPath(root);
  let minDepth = 0;
  if (drive) {
    stack.push(drive);
    minDepth = 1;
    stack.push(...rootParts.slice(1));
  } else if (unc) {
    const parts = root
      .replace(/^[\\/]+/, '')
      .split(/[\\/]+/)
      .filter(Boolean);
    minDepth = Math.min(2, parts.length);
    stack.push(...parts);
  } else {
    stack.push(...rootParts);
  }

  for (const segment of splitPath(requested)) {
    if (segment === '.') continue;
    if (segment === '..') {
      if (stack.length > minDepth) stack.pop();
      continue;
    }
    stack.push(segment);
  }

  if (drive) {
    if (stack.length === 1) return `${stack[0]}${separator}`;
    return stack.join(separator);
  }
  if (unc) return `${separator}${separator}${stack.join(separator)}`;
  if (unixAbs) return stack.length === 0 ? separator : `${separator}${stack.join(separator)}`;
  return stack.join(separator) || root;
}

type ResolvedToolPath = {
  path: string;
  absolute: boolean;
};

/** 解析展示路径，并记录模型传入的是否为绝对路径，供区外计划文件开放点击 */
function resolveToolPath(
  args: Record<string, unknown>,
  workspaceRoot: string | undefined,
): ResolvedToolPath {
  const requested = cleanDisplayPath(textArg(args, 'path')?.trim() ?? '');
  return {
    path: resolveDisplayPath(requested, workspaceRoot),
    absolute: isAbsolutePath(requested),
  };
}

function resultLines(output: string): string[] {
  return output
    .replace(/\r?\n$/, '')
    .split(/\r?\n/)
    .filter((line) => line.length > 0);
}

/** 去掉末尾给模型的截断提示，避免它被当成一条结果 */
function splitTruncated(lines: string[]): { lines: string[]; truncated: boolean } {
  if (!lines.at(-1)?.startsWith(TRUNCATED_RESULT_PREFIX)) return { lines, truncated: false };
  return { lines: lines.slice(0, -1), truncated: true };
}

function isEmptyResult(toolName: string, output: string): boolean {
  if (toolName === 'list_dir') {
    return output.includes('是空目录，或其中的条目都被 .gitignore 忽略');
  }
  if (toolName === 'glob') return output.startsWith('没有匹配 ');
  if (toolName === 'grep') return output.startsWith('没有找到匹配 ');
  if (toolName === 'read_file') {
    const text = output.trim();
    return !text.includes('\n') && /^.+ 是空文件$/.test(text);
  }
  return false;
}

function plain(text: string): ToolTextSegment[] {
  return text ? [{ text }] : [];
}

/** 路径片段；工作区内路径或调用方明确传入的绝对路径附上打开目标 */
function pathSegment(
  text: string,
  workspaceRoot: string | undefined,
  allowOutside = false,
): ToolTextSegment {
  const display = cleanDisplayPath(text);
  if (!display || display === '工作区根目录') return { text: display };
  const target = isAbsolutePath(display)
    ? display
    : workspaceRoot
      ? resolveDisplayPath(display, workspaceRoot)
      : undefined;
  if (!target || !isAbsolutePath(target)) return { text: display };
  if (!workspaceRoot || (!allowOutside && !isSameOrWithin(target, workspaceRoot))) {
    return { text: display };
  }
  const opened = cleanDisplayPath(target);
  const trimmed = opened.replace(/[\\/]+$/, '');
  // 盘符根目录去掉末尾分隔符后会变成 D:，打开时仍需保留根目录分隔符
  const openPath = /^[a-zA-Z]:$/.test(trimmed)
    ? `${trimmed}${opened.includes('\\') ? '\\' : '/'}`
    : trimmed || opened;
  return { text: display, openPath };
}

/** 把说明中出现的路径拆成可点击片段 */
function withPath(
  before: string,
  path: string,
  after: string,
  workspaceRoot: string | undefined,
  allowOutside = false,
): ToolTextSegment[] {
  return [
    ...(before ? [{ text: before }] : []),
    pathSegment(path, workspaceRoot, allowOutside),
    ...(after ? [{ text: after }] : []),
  ];
}

/** 参数说明中的「路径：...」行，把路径做成可点击片段 */
function argumentSegments(
  args: string | undefined,
  toolName: string | undefined,
  workspaceRoot: string | undefined,
): ToolTextSegment[] {
  const text = formatArguments(args, toolName, workspaceRoot);
  const segments: ToolTextSegment[] = [];
  text.split('\n').forEach((line, index) => {
    if (index > 0) segments.push({ text: '\n' });
    if (line.startsWith('路径：')) {
      const value = line.slice('路径：'.length);
      segments.push({ text: '路径：' }, pathSegment(value, workspaceRoot, isAbsolutePath(value)));
    } else {
      segments.push({ text: line });
    }
  });
  return segments;
}

function appendText(segments: ToolTextSegment[], text: string): ToolTextSegment[] {
  return [...segments, { text }];
}

/** 把说明开头的操作动词换成带区外含义的说法 */
function replaceSummaryPrefix(
  summary: ToolTextSegment[],
  from: string,
  to: string,
): ToolTextSegment[] {
  const first = summary[0];
  if (!first || first.openPath || first.tagged || !first.text.startsWith(from)) return summary;
  return [{ ...first, text: `${to}${first.text.slice(from.length)}` }, ...summary.slice(1)];
}

/** 区外审批的操作类型写进工具卡描述，避免审批卡里再单独标一行 */
function applyOutsideApprovalSummary(
  content: ToolContent,
  approval: ApprovalDto | undefined,
  name: string | undefined,
): ToolContent {
  if (!approval || approval.kind === 'shell') return content;
  let summary = content.summary;
  if (approval.kind === 'outsideRead') {
    if (name === 'read_file' || name === 'list_dir') {
      summary = replaceSummaryPrefix(summary, '读取 ', '区外读取 ');
    } else if (name === 'grep' || name === 'glob') {
      summary = replaceSummaryPrefix(summary, '在 ', '在区外 ');
    }
  } else if (name === 'write_file') {
    summary = replaceSummaryPrefix(summary, '写入 ', '区外写入 ');
  } else if (name === 'edit_file') {
    summary = replaceSummaryPrefix(summary, '编辑 ', '区外编辑 ');
  }
  return { ...content, summary };
}

function isPatternBoundary(char: string | undefined): boolean {
  return char === undefined || char === ' ' || char === '，' || char === '。';
}

/** 在无结果提示中找出以空格或标点隔开的模式位置 */
function findPattern(text: string, pattern: string): number {
  if (!pattern) return -1;
  let from = 0;
  while (from <= text.length) {
    const index = text.indexOf(pattern, from);
    if (index < 0) return -1;
    const before = index === 0 ? undefined : text[index - 1];
    const after = text[index + pattern.length];
    if (isPatternBoundary(before) && isPatternBoundary(after)) return index;
    from = index + 1;
  }
  return -1;
}

/** 把无结果提示里以空格隔开的模式标成代码样式 */
function tagPatterns(text: string, patterns: string[]): ToolTextSegment[] {
  const segments: ToolTextSegment[] = [];
  let rest = text;
  for (const pattern of patterns) {
    const index = findPattern(rest, pattern);
    if (index < 0) continue;
    const before = rest.slice(0, index);
    if (before) segments.push({ text: before });
    segments.push({ text: pattern, tagged: true });
    rest = rest.slice(index + pattern.length);
  }
  if (rest) segments.push({ text: rest });
  return segments;
}

type ToolContentInput = {
  name?: string;
  arguments?: string;
  output?: string;
  failed: boolean;
  running: boolean;
  workspaceRoot?: string;
  approval?: ApprovalDto;
};

function countTextLines(text: string): number {
  const normalized = text.replace(/\r\n?/g, '\n');
  if (normalized.length === 0) return 0;
  return normalized.endsWith('\n')
    ? normalized.split('\n').length - 1
    : normalized.split('\n').length;
}

/** 从写后摘要中取出实际增删行数，避免把「唯一匹配」的固定 1 处当成改动规模 */
function appendEditStats(summary: ToolTextSegment[], output: string): ToolTextSegment[] {
  const matched = /（\+(\d+) -(\d+) 行）$/.exec(output.trim());
  if (!matched?.[1] || !matched[2]) return appendText(summary, '。');
  const added = Number(matched[1]);
  const removed = Number(matched[2]);
  if (added === 0 && removed === 0) return appendText(summary, '，内容未变化。');
  const changes: string[] = [];
  if (added > 0) changes.push(`新增 ${added} 行`);
  if (removed > 0) changes.push(`删除 ${removed} 行`);
  return appendText(summary, `，${changes.join('、')}。`);
}

function fallbackToolContent({
  name,
  arguments: args,
  output,
  workspaceRoot,
}: ToolContentInput): ToolContent {
  return {
    summary: [{ text: '参数\n' }, ...argumentSegments(args, name, workspaceRoot)],
    items: [],
    text: output == null || output === '' ? undefined : plain(output),
  };
}

/** 写入文件：说明目标、行数，展开后直接展示写入内容 */
function formatWriteFileContent(
  parsed: Record<string, unknown>,
  output: string | undefined,
  failed: boolean,
  running: boolean,
  workspaceRoot: string | undefined,
): ToolContent {
  const resolvedPath = resolveToolPath(parsed, workspaceRoot);
  const path = resolvedPath.path;
  const summary = withPath('写入 ', path, ' 文件', workspaceRoot, resolvedPath.absolute);
  if (running || output == null) return { summary: appendText(summary, '。'), items: [] };
  if (failed) {
    return {
      summary: appendText(summary, '失败。'),
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  const content = rawTextArg(parsed, 'content');
  if (content === undefined) {
    return {
      summary: appendText(summary, '。'),
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  return {
    summary: appendText(summary, `，共 ${countTextLines(content)} 行。`),
    items: [],
    file: {
      name: cleanDisplayPath(rawTextArg(parsed, 'path') ?? path),
      // 文件视图会为末尾换行额外画一行，展示时按读取结果的口径去掉
      contents: content.replace(/\r?\n$/, ''),
      startingLine: 1,
    },
  };
}

/** 编辑文件：说明目标，展开后展示替换前后的 diff */
function formatEditFileContent(
  parsed: Record<string, unknown>,
  output: string | undefined,
  failed: boolean,
  running: boolean,
  workspaceRoot: string | undefined,
): ToolContent {
  const resolvedPath = resolveToolPath(parsed, workspaceRoot);
  const path = resolvedPath.path;
  const summary = withPath('编辑 ', path, ' 文件', workspaceRoot, resolvedPath.absolute);
  if (running || output == null) return { summary: appendText(summary, '。'), items: [] };
  if (failed) {
    return {
      summary: appendText(summary, '失败。'),
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  const oldContents = rawTextArg(parsed, 'old_text');
  const newContents = rawTextArg(parsed, 'new_text');
  if (oldContents === undefined || newContents === undefined) {
    return {
      summary: appendText(summary, '。'),
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  const completedSummary = appendEditStats(summary, output);
  if (oldContents === newContents) {
    return {
      summary: completedSummary,
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  return {
    summary: completedSummary,
    items: [],
    diff: {
      name: cleanDisplayPath(rawTextArg(parsed, 'path') ?? path),
      oldContents,
      newContents,
    },
  };
}

function ensureSentenceEnding(text: string): string {
  return /[。！？.!?]$/.test(text) ? text : `${text}。`;
}

/** 提交计划：折叠说明只写标题，摘要放进展开内容，避免长摘要占满卡片 */
function formatSubmitPlanContent(
  parsed: Record<string, unknown>,
  output: string | undefined,
  failed: boolean,
  running: boolean,
): ToolContent {
  const title = rawTextArg(parsed, 'title')?.trim();
  const abstract = rawTextArg(parsed, 'summary')?.trim();
  if (running || output == null) return { summary: [{ text: '正在提交计划…' }], items: [] };
  if (failed) {
    return {
      summary: [{ text: '提交计划失败。' }],
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  return {
    summary: [{ text: title ? `「${title}」已提交。` : '计划已提交。' }],
    items: [],
    text: abstract ? plain(ensureSentenceEnding(abstract)) : undefined,
  };
}

/** 开始执行计划：只说明结果，不展示空参数。 */
function formatStartPlanContent(
  output: string | undefined,
  failed: boolean,
  running: boolean,
): ToolContent {
  const summary: ToolTextSegment[] = [{ text: '开始执行当前计划' }];
  if (running || output == null) return { summary: appendText(summary, '…'), items: [] };
  if (failed) {
    return {
      summary: appendText(summary, '失败。'),
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  return { summary: [{ text: '执行快照已冻结。' }], items: [] };
}

/**
 * 更新待办：用待办序号和中文状态说明操作，成功后补上待办文字与进度；
 * 未写回磁盘等附加说明放进展开内容。
 */
function formatUpdatePlanStepContent(
  parsed: Record<string, unknown>,
  output: string | undefined,
  failed: boolean,
  running: boolean,
): ToolContent {
  const step = textArg(parsed, 'step');
  const status = textArg(parsed, 'status');
  const label = (status && PLAN_STEP_STATUS_LABELS[status]) ?? status;
  const target = step ? `待办 ${step} ` : '待办';
  const summary: ToolTextSegment[] = [
    { text: label ? `将${target}标为${label}` : `更新${target.trimEnd()}` },
  ];
  if (running || output == null) return { summary: appendText(summary, '…'), items: [] };
  if (failed) {
    return {
      summary: [{ text: `更新${target}失败。` }],
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  const [first = '', ...rest] = output.replace(/\r?\n$/, '').split(/\r?\n/);
  const note = rest.join('\n');
  const matched = /^待办 \d+「(.*)」已标为 \S+，进度 (\d+) \/ (\d+)$/.exec(first);
  if (!matched || !label) {
    return { summary: appendText(summary, '。'), items: [], text: plain(output) };
  }
  const [, text, done, total] = matched;
  return {
    summary: [{ text: `${target.trimEnd()}「${text}」已标为${label}，进度 ${done} / ${total}。` }],
    items: [],
    text: note ? plain(note) : undefined,
  };
}

/** 撤销计划：只说明结果，不展示空参数。 */
function formatDiscardPlanContent(
  output: string | undefined,
  failed: boolean,
  running: boolean,
): ToolContent {
  const summary: ToolTextSegment[] = [{ text: '撤销当前计划' }];
  if (running || output == null) return { summary: appendText(summary, '…'), items: [] };
  if (failed) {
    return {
      summary: appendText(summary, '失败。'),
      items: [],
      text: output ? plain(output) : undefined,
    };
  }
  return {
    summary: [{ text: '已撤销，计划文档和工作区文件均未改动。' }],
    items: [],
  };
}

function parseGrepContent(
  lines: string[],
  workspaceRoot: string | undefined,
  pattern: string | undefined,
  caseInsensitive: boolean,
): ToolGrepContent {
  const groups = new Map<string, ToolGrepGroup>();
  const unparsed: string[] = [];
  for (const line of lines) {
    const matched = /^(.*?):(\d+):(.*)$/.exec(line);
    if (!matched?.[1] || !matched[2]) {
      unparsed.push(line);
      continue;
    }
    const [, rawPath, rawLine, text] = matched;
    let group = groups.get(rawPath);
    if (!group) {
      const segment = pathSegment(rawPath, workspaceRoot, isAbsolutePath(rawPath));
      group = {
        path: segment.text,
        ...(segment.openPath ? { openPath: segment.openPath } : {}),
        matches: [],
      };
      groups.set(rawPath, group);
    }
    group.matches.push({ line: Number(rawLine), text: text ?? '' });
  }
  return {
    pattern,
    caseInsensitive,
    groups: [...groups.values()],
    unparsed,
  };
}

function formatGrepContent(
  parsed: Record<string, unknown>,
  output: string | undefined,
  failed: boolean,
  running: boolean,
  workspaceRoot: string | undefined,
): ToolContent {
  const resolvedPath = resolveToolPath(parsed, workspaceRoot);
  const path = resolvedPath.path;
  const pattern = textArg(parsed, 'pattern');
  const glob = textArg(parsed, 'glob');
  const taggedPatterns: string[] = [];
  let summary: ToolTextSegment[];
  if (pattern) {
    summary = [
      ...withPath('在 ', path, ' 中搜索 ', workspaceRoot, resolvedPath.absolute),
      { text: pattern, tagged: true },
    ];
    taggedPatterns.push(pattern);
  } else {
    summary = withPath('在 ', path, ' 中搜索内容', workspaceRoot, resolvedPath.absolute);
  }
  if (glob) {
    summary = [...summary, { text: '，文件过滤 ' }, { text: glob, tagged: true }];
    taggedPatterns.push(glob);
  }
  const caseInsensitive = parsed.case_insensitive === true;
  if (caseInsensitive) summary = appendText(summary, '，忽略大小写');

  if (running || output == null) {
    return { summary: appendText(summary, '。'), items: [] };
  }
  if (failed) {
    return { summary: appendText(summary, '失败。'), items: [], text: plain(output) };
  }

  const empty = isEmptyResult('grep', output);
  const { lines, truncated } = splitTruncated(empty ? [] : resultLines(output));
  if (empty) {
    // 说明里已写结果数，没有匹配时不再展开后端原文
    return { summary: appendText(summary, `，共 ${lines.length} 个结果。`), items: [] };
  }
  if (lines.length === 0) {
    return { summary: appendText(summary, '，共 0 个结果。'), items: [] };
  }
  const grep = parseGrepContent(lines, workspaceRoot, pattern, caseInsensitive);
  const count = truncated
    ? `结果过多，只返回前 ${lines.length} 个结果`
    : `共 ${lines.length} 个结果`;
  summary = appendText(summary, `，${count}，涉及 ${grep.groups.length} 个文件。`);
  return {
    summary,
    items: [],
    grep,
  };
}

/**
 * 组织工具卡片的说明与展开内容：说明操作对象和结果，写文件展示写入内容，
 * 编辑文件展示 diff；目录和查找结果逐条列出，搜索结果按文件分组，模式类参数用代码样式区分。
 */
export function formatToolContent(input: ToolContentInput): ToolContent {
  return applyOutsideApprovalSummary(formatToolContentBody(input), input.approval, input.name);
}

function formatToolContentBody({
  name,
  arguments: args,
  output,
  failed,
  running,
  workspaceRoot,
}: ToolContentInput): ToolContent {
  const parsed = parseArguments(args);
  if (name === 'write_file' && parsed) {
    return formatWriteFileContent(parsed, output, failed, running, workspaceRoot);
  }
  if (name === 'edit_file' && parsed) {
    return formatEditFileContent(parsed, output, failed, running, workspaceRoot);
  }
  if (name === 'submit_plan' && parsed) {
    return formatSubmitPlanContent(parsed, output, failed, running);
  }
  if (name === 'discard_plan') {
    return formatDiscardPlanContent(output, failed, running);
  }
  if (name === 'start_plan') {
    return formatStartPlanContent(output, failed, running);
  }
  if (name === 'update_plan_step' && parsed) {
    return formatUpdatePlanStepContent(parsed, output, failed, running);
  }
  if (name === 'grep' && parsed) {
    return formatGrepContent(parsed, output, failed, running, workspaceRoot);
  }
  const known = name === 'list_dir' || name === 'read_file' || name === 'glob';
  if (!known || !parsed || !name) {
    return fallbackToolContent({ name, arguments: args, output, failed, running, workspaceRoot });
  }

  const resolvedPath = resolveToolPath(parsed, workspaceRoot);
  const path = resolvedPath.path;
  let summary: ToolTextSegment[];
  const list = name !== 'read_file';
  const pattern = textArg(parsed, 'pattern');
  const taggedPatterns: string[] = [];

  if (name === 'list_dir') {
    summary = withPath('读取 ', path, ' 目录', workspaceRoot, resolvedPath.absolute);
  } else if (name === 'read_file') {
    let after = ' 文件';
    const start = textArg(parsed, 'start_line');
    const end = textArg(parsed, 'end_line');
    if (start && end) after += `，第 ${start} 行至第 ${end} 行`;
    else if (start) after += `，从第 ${start} 行开始`;
    else if (end) after += `，到第 ${end} 行为止`;
    summary = withPath('读取 ', path, after, workspaceRoot, resolvedPath.absolute);
  } else {
    if (pattern) {
      summary = [
        ...withPath('在 ', path, ' 中按文件名模式 ', workspaceRoot, resolvedPath.absolute),
        { text: pattern, tagged: true },
        { text: ' 查找文件' },
      ];
      taggedPatterns.push(pattern);
    } else {
      summary = withPath('在 ', path, ' 中查找文件', workspaceRoot, resolvedPath.absolute);
    }
  }

  if (running || output == null) {
    return { summary: appendText(summary, '。'), items: [] };
  }

  if (failed) {
    return { summary: appendText(summary, '失败。'), items: [], text: plain(output) };
  }

  const empty = isEmptyResult(name, output);
  const rawLines = empty ? [] : resultLines(output);
  const { lines, truncated } = list
    ? splitTruncated(rawLines)
    : { lines: rawLines, truncated: false };
  const unit = name === 'read_file' ? '行' : '个结果';
  summary = appendText(
    summary,
    truncated ? `，结果过多，只返回 ${lines.length} 个结果。` : `，共 ${lines.length} ${unit}。`,
  );

  if (empty) {
    // 查找文件没有匹配时说明里已写结果数，不再展开后端原文
    if (name === 'glob') return { summary, items: [] };
    return {
      summary,
      items: [],
      text: tagPatterns(output.trim(), taggedPatterns),
    };
  }
  if (lines.length === 0) return { summary, items: [] };
  if (!list) {
    const file = parseFileContent(output, cleanDisplayPath(textArg(parsed, 'path') ?? ''));
    if (file) return { summary, items: [], file };
    return {
      summary,
      items: [],
      text: plain(output.replace(/\r?\n$/, '')),
    };
  }
  return {
    summary,
    items: lines.map((line) => resultItem(line, workspaceRoot)),
  };
}

/** 与 ToolDetail 的展示内容保持一致，决定卡片是否需要展开入口 */
export function hasToolDetail(part: ChatPart, content: ToolContent): boolean {
  if (part.approval || part.name === 'run_shell') return true;
  // 等待作答时题目在输入框上方的提问卡，时间线里不再展开一份
  if (part.name === 'ask_question') {
    return !isQuestionWaiting(part) && Boolean(part.questions?.length);
  }
  return hasToolResultDetails(part.name, content);
}

/** 当前工具是否有可展示的结果内容 */
export function hasToolResultDetails(toolName: string | undefined, content: ToolContent): boolean {
  switch (toolName) {
    case 'grep':
      return content.grep != null || content.text != null;
    case 'list_dir':
    case 'glob':
      return content.items.length > 0 || content.text != null;
    case 'read_file':
    case 'write_file':
      return content.file != null || content.text != null;
    case 'edit_file':
      return content.diff != null || content.text != null;
    default:
      return content.text != null;
  }
}

/** 执行命令的描述：权限说明和超时上限；没有审批信息时只显示权限说明 */
export function formatShellDescription(part: ChatPart): ToolTextSegment[] {
  const approval = part.approval;
  return [
    {
      text:
        approval?.kind === 'shell'
          ? `${SHELL_PERMISSION_NOTICE} · ${approval.timeoutSeconds} 秒超时终止`
          : SHELL_PERMISSION_NOTICE,
    },
  ];
}

/** read_file 输出的每行以右对齐的行号和竖线开头，例如 `    10|line 10` */
const FILE_LINE_PREFIX = /^ *(\d+)\|(.*)$/;

/**
 * 去掉 read_file 输出每行前面的行号，保留文件内容本身，并记下起始行号。
 * 有任意一行不符合这个格式时返回 undefined，由调用方按原文展示，避免丢掉内容。
 */
export function parseFileContent(output: string, name: string): ToolFileContent | undefined {
  const lines = output.replace(/\r?\n$/, '').split(/\r?\n/);
  const contents: string[] = [];
  let startingLine: number | undefined;
  for (const line of lines) {
    const matched = FILE_LINE_PREFIX.exec(line);
    if (!matched?.[1]) return undefined;
    startingLine ??= Number(matched[1]);
    contents.push(matched[2] ?? '');
  }
  if (startingLine == null) return undefined;
  return { name, contents: contents.join('\n'), startingLine };
}

/** 目录和查找结果中的路径做成可点击片段 */
function resultItem(line: string, workspaceRoot: string | undefined): ToolTextSegment[] {
  if (line.startsWith('[无法读取:')) return plain(line);
  return [pathSegment(line, workspaceRoot, isAbsolutePath(line))];
}
