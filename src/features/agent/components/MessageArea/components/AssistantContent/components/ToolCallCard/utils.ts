import type { ChatPart } from '../../../../../../types';
import type { DurationValue } from '../DurationText/types';
import {
  TOOL_ARGUMENT_LABELS,
  TOOL_ARGUMENT_LABELS_BY_TOOL,
  TOOL_DISPLAY_NAMES,
} from './constants';
import type { ToolContent, ToolFileContent, ToolTextSegment } from './types';

/** 工具调用耗时文案；尚未结束时不返回 */
export function formatDuration(part: ChatPart): DurationValue | undefined {
  if (part.endedAt == null) return undefined;
  const ms = Math.max(0, part.endedAt - part.startedAt);
  return ms < 1000
    ? { duration: ms, unit: '毫秒' }
    : { duration: (ms / 1000).toFixed(1), unit: '秒' };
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
    return `${label}：${formatValue(value)}`;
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

function isAbsolutePath(path: string): boolean {
  return /^[a-zA-Z]:[\\/]/.test(path) || path.startsWith('\\\\') || path.startsWith('/');
}

function pathKey(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, '') || path;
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
  const requested = path?.trim() ?? '';
  if (!workspaceRoot) return requested || '工作区根目录';
  if (requested && isAbsolutePath(requested)) return requested;

  const separator = workspaceRoot.includes('\\') ? '\\' : '/';
  const root = workspaceRoot.replace(/[\\/]+$/, '') || workspaceRoot;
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

function pathArg(args: Record<string, unknown>, workspaceRoot: string | undefined): string {
  return resolveDisplayPath(textArg(args, 'path'), workspaceRoot);
}

function resultLines(output: string): string[] {
  return output
    .replace(/\r?\n$/, '')
    .split(/\r?\n/)
    .filter((line) => line.length > 0);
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

/** 路径片段；能确定绝对路径时附上点击打开的目标 */
function pathSegment(text: string, workspaceRoot: string | undefined): ToolTextSegment {
  if (!text || text === '工作区根目录') return { text };
  const target = isAbsolutePath(text)
    ? text
    : workspaceRoot
      ? resolveDisplayPath(text, workspaceRoot)
      : undefined;
  if (!target || !isAbsolutePath(target)) return { text };
  // 区外路径只展示，避免把拒绝访问的目标交给系统打开
  if (!workspaceRoot || !isSameOrWithin(target, workspaceRoot)) return { text };
  const trimmed = target.replace(/[\\/]+$/, '');
  // 盘符根目录去掉末尾分隔符后会变成 D:，打开时仍需保留根目录分隔符
  const openPath = /^[a-zA-Z]:$/.test(trimmed)
    ? `${trimmed}${target.includes('\\') ? '\\' : '/'}`
    : trimmed || target;
  return { text, openPath };
}

/** 把说明中出现的路径拆成可点击片段 */
function withPath(
  before: string,
  path: string,
  after: string,
  workspaceRoot: string | undefined,
): ToolTextSegment[] {
  return [
    ...(before ? [{ text: before }] : []),
    pathSegment(path, workspaceRoot),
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
      segments.push({ text: '路径：' }, pathSegment(value, workspaceRoot));
    } else {
      segments.push({ text: line });
    }
  });
  return segments;
}

function appendText(segments: ToolTextSegment[], text: string): ToolTextSegment[] {
  return [...segments, { text }];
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
};

/**
 * 按 Markdown 文件的写法组织展开内容：先写一句说明操作对象和结果数量，
 * 目录、查找和搜索的结果逐条列出。正则表达式和文件名模式单独标出，供界面用代码样式显示。
 */
export function formatToolContent({
  name,
  arguments: args,
  output,
  failed,
  running,
  workspaceRoot,
}: ToolContentInput): ToolContent {
  const known = name === 'list_dir' || name === 'read_file' || name === 'glob' || name === 'grep';
  const parsed = parseArguments(args);
  if (!known || !parsed || !name) {
    return {
      summary: [{ text: '参数\n' }, ...argumentSegments(args, name, workspaceRoot)],
      items: [],
      text: output == null || output === '' ? undefined : plain(output),
    };
  }

  const path = pathArg(parsed, workspaceRoot);
  let summary: ToolTextSegment[];
  const list = name !== 'read_file';
  const pattern = textArg(parsed, 'pattern');
  const glob = name === 'grep' ? textArg(parsed, 'glob') : undefined;
  const taggedPatterns: string[] = [];

  if (name === 'list_dir') {
    summary = withPath('读取 ', path, ' 目录', workspaceRoot);
  } else if (name === 'read_file') {
    let after = ' 文件';
    const start = textArg(parsed, 'start_line');
    const end = textArg(parsed, 'end_line');
    if (start && end) after += `，第 ${start} 行至第 ${end} 行`;
    else if (start) after += `，从第 ${start} 行开始`;
    else if (end) after += `，到第 ${end} 行为止`;
    summary = withPath('读取 ', path, after, workspaceRoot);
  } else if (name === 'glob') {
    if (pattern) {
      summary = [
        ...withPath('在 ', path, ' 中按文件名模式 ', workspaceRoot),
        { text: pattern, tagged: true },
        { text: ' 查找文件' },
      ];
      taggedPatterns.push(pattern);
    } else {
      summary = withPath('在 ', path, ' 中查找文件', workspaceRoot);
    }
  } else {
    if (pattern) {
      summary = [
        ...withPath('在 ', path, ' 中搜索 ', workspaceRoot),
        { text: pattern, tagged: true },
      ];
      taggedPatterns.push(pattern);
    } else {
      summary = withPath('在 ', path, ' 中搜索内容', workspaceRoot);
    }
    if (glob) {
      summary = [...summary, { text: '，文件过滤 ' }, { text: glob, tagged: true }];
      taggedPatterns.push(glob);
    }
    if (parsed.case_insensitive === true) summary = appendText(summary, '，忽略大小写');
  }

  if (running || output == null) {
    return { summary: appendText(summary, '。'), items: [] };
  }

  if (failed) {
    return { summary: appendText(summary, '失败。'), items: [], text: plain(output) };
  }

  const empty = isEmptyResult(name, output);
  const lines = empty ? [] : resultLines(output);
  const unit = name === 'read_file' ? '行' : '个结果';
  summary = appendText(summary, `，共 ${lines.length} ${unit}。`);

  if (empty) {
    return {
      summary,
      items: [],
      text: tagPatterns(output.trim(), taggedPatterns),
    };
  }
  if (lines.length === 0) return { summary, items: [] };
  if (!list) {
    const file = parseFileContent(output, textArg(parsed, 'path') ?? '');
    if (file) return { summary, items: [], file };
    return {
      summary,
      items: [],
      text: plain(output.replace(/\r?\n$/, '')),
    };
  }
  return {
    summary,
    items: lines.map((line) => resultItem(name, line, workspaceRoot)),
  };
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

/** 目录、查找和搜索结果中的路径做成可点击片段 */
function resultItem(
  name: string,
  line: string,
  workspaceRoot: string | undefined,
): ToolTextSegment[] {
  if (line.startsWith('[无法读取:')) return plain(line);
  if (name === 'grep') {
    const matched = /^(.*?):(\d+:| \[无法搜索:)/.exec(line);
    if (!matched?.[1]) return plain(line);
    const path = matched[1];
    return [pathSegment(path, workspaceRoot), { text: line.slice(path.length) }];
  }
  return [pathSegment(line, workspaceRoot)];
}
