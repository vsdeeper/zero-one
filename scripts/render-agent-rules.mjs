/**
 * 从 agent-rules/*.md 生成本机 Cursor 与 Claude Code 规则（不进版本库）。
 * 源文件头只认 description、alwaysApply、paths。Cursor 路径规则只写 description，由智能体按描述决定是否载入；Claude 写入 description 供查看，加载仍只看 paths。
 *
 * 用法：node scripts/render-agent-rules.mjs [--check]
 */
import { existsSync, mkdirSync, readdirSync, readFileSync, unlinkSync, writeFileSync } from 'fs';
import { dirname, join, relative } from 'path';
import { fileURLToPath, pathToFileURL } from 'url';

const SOURCE_DIR = 'agent-rules';
const CURSOR_DIR = join('.cursor', 'rules');
const CLAUDE_DIR = join('.claude', 'rules');

/**
 * 解析一条源规则。
 * 只接受两种组合：alwaysApply 为 true 且没有 paths；或 alwaysApply 为 false 且 paths 非空。
 * @param {string} text
 * @param {string} filename 报错时用的文件名
 */
export function parseRuleSource(text, filename = 'rule') {
  const normalized = text.replace(/\r\n/g, '\n');
  if (!normalized.startsWith('---\n')) {
    throw new Error(`${filename}: 缺少文件头`);
  }
  const end = normalized.indexOf('\n---\n', 4);
  if (end === -1) {
    throw new Error(`${filename}: 文件头未闭合`);
  }

  const frontmatter = normalized.slice(4, end);
  const body = normalized.slice(end + '\n---\n'.length).replace(/^\n/, '');
  const parsed = parseFrontmatter(frontmatter, filename);
  if (!parsed.description) {
    throw new Error(`${filename}: description 为空`);
  }
  if (parsed.alwaysApply && parsed.paths.length > 0) {
    throw new Error(`${filename}: alwaysApply 为 true 时不能写 paths`);
  }
  if (!parsed.alwaysApply && parsed.paths.length === 0) {
    throw new Error(`${filename}: alwaysApply 为 false 时必须写 paths`);
  }
  for (const pattern of parsed.paths) {
    assertGlobSafe(pattern, filename);
  }
  return { ...parsed, body };
}

/**
 * 生成 Cursor 规则。路径规则不写 globs，避免匹配文件时把全部候选规则整份附加进上下文。
 * @param {{ description: string, alwaysApply: boolean, paths: string[], body: string }} rule
 */
export function renderCursorRule(rule) {
  return `---\ndescription: ${formatScalar(rule.description)}\nalwaysApply: ${rule.alwaysApply}\n---\n\n${withTrailingNewline(rule.body)}`;
}

/**
 * 生成 Claude Code 规则。description 只给查看，Claude 加载时忽略；alwaysApply 为 true 时不写 paths，每次会话都加载。
 * @param {{ description: string, alwaysApply: boolean, paths: string[], body: string }} rule
 */
export function renderClaudeRule(rule) {
  const description = `description: ${formatScalar(rule.description)}`;
  if (rule.alwaysApply) {
    return `---\n${description}\n---\n\n${withTrailingNewline(rule.body)}`;
  }
  const paths = rule.paths.map((pattern) => `  - ${JSON.stringify(pattern)}`).join('\n');
  return `---\n${description}\npaths:\n${paths}\n---\n\n${withTrailingNewline(rule.body)}`;
}

/**
 * 比较已生成文件和源文件。返回不一致说明；空数组表示一致。
 * @param {string} root 仓库根目录
 */
export function diffRuleOutputs(root) {
  const expected = expectedOutputs(root);
  return [
    ...diffDirectory(join(root, CURSOR_DIR), expected.cursor),
    ...diffDirectory(join(root, CLAUDE_DIR), expected.claude),
  ];
}

/**
 * 写出两套规则，并删除源文件里已经没有的旧产物。
 * @param {string} root 仓库根目录
 */
export function writeRuleOutputs(root) {
  const expected = expectedOutputs(root);
  const removed = [
    ...writeDirectory(join(root, CURSOR_DIR), expected.cursor),
    ...writeDirectory(join(root, CLAUDE_DIR), expected.claude),
  ];
  return { count: expected.cursor.size, removed };
}

/** 读取 agent-rules，得到两边应有的文件内容。 */
function expectedOutputs(root) {
  const sourceDir = join(root, SOURCE_DIR);
  if (!existsSync(sourceDir)) {
    throw new Error(`缺少源目录 ${SOURCE_DIR}`);
  }
  const names = readdirSync(sourceDir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith('.md'))
    .map((entry) => entry.name)
    .sort();
  if (names.length === 0) {
    throw new Error(`${SOURCE_DIR} 里没有 .md 源文件`);
  }

  const cursor = new Map();
  const claude = new Map();
  for (const name of names) {
    const text = readFileSync(join(sourceDir, name), 'utf8');
    const rule = parseRuleSource(text, name);
    const base = name.slice(0, -'.md'.length);
    cursor.set(`${base}.mdc`, renderCursorRule(rule));
    claude.set(name, renderClaudeRule(rule));
  }
  return { cursor, claude };
}

/** 解析文件头。未知字段直接失败，避免静默丢掉 description 或 paths。 */
function parseFrontmatter(frontmatter, filename) {
  /** @type {string | undefined} */
  let description;
  /** @type {boolean | undefined} */
  let alwaysApply;
  /** @type {string[]} */
  const paths = [];
  let sawPaths = false;
  let inPaths = false;

  for (const line of frontmatter.split('\n')) {
    if (line.trim() === '') continue;
    if (inPaths && line.startsWith('  - ')) {
      paths.push(parsePathItem(line.slice(4).trim(), filename));
      continue;
    }
    inPaths = false;
    const match = /^(description|alwaysApply|paths):\s*(.*)$/.exec(line);
    if (!match) {
      throw new Error(`${filename}: 无法识别的文件头 ${JSON.stringify(line)}`);
    }
    const [, key, value] = match;
    if (key === 'description') {
      if (description !== undefined) throw new Error(`${filename}: description 重复`);
      description = unquote(value, filename);
    } else if (key === 'alwaysApply') {
      if (alwaysApply !== undefined) throw new Error(`${filename}: alwaysApply 重复`);
      if (value !== 'true' && value !== 'false') {
        throw new Error(`${filename}: alwaysApply 只能是 true 或 false`);
      }
      alwaysApply = value === 'true';
    } else {
      if (sawPaths) throw new Error(`${filename}: paths 重复`);
      sawPaths = true;
      if (value !== '') {
        throw new Error(`${filename}: paths 必须写成列表`);
      }
      inPaths = true;
    }
  }

  if (description === undefined) throw new Error(`${filename}: 缺少 description`);
  if (alwaysApply === undefined) throw new Error(`${filename}: 缺少 alwaysApply`);
  return { description, alwaysApply, paths };
}

/** 解析 paths 列表里的一项。 */
function parsePathItem(value, filename) {
  const pattern = unquote(value, filename);
  if (!pattern) throw new Error(`${filename}: paths 含空路径`);
  return pattern;
}

/** 去掉成对引号。双引号按 JSON 字符串解析，以便花括号路径可以写进 YAML。 */
function unquote(value, filename) {
  if (value.startsWith('"') && value.endsWith('"')) {
    try {
      const parsed = JSON.parse(value);
      if (typeof parsed !== 'string') throw new Error('not a string');
      return parsed;
    } catch {
      throw new Error(`${filename}: 无法解析引号字符串 ${value}`);
    }
  }
  if (value.startsWith("'") && value.endsWith("'") && value.length >= 2) {
    return value.slice(1, -1);
  }
  return value;
}

/** 路径会写进 Claude 规则；空格、井号或冒号容易让匹配模式被截断。 */
function assertGlobSafe(pattern, filename) {
  if (/[\s#:]/.test(pattern)) {
    throw new Error(`${filename}: 路径不能含空格、# 或冒号: ${pattern}`);
  }
}

/** 描述里出现冒号或井号时加引号，避免 YAML 把后半段当成别的字段。 */
function formatScalar(value) {
  if (/[:#]|^\s|\s$/.test(value)) return JSON.stringify(value);
  return value;
}

/** 保证文件以换行结束，且不额外补出空行。 */
function withTrailingNewline(body) {
  if (!body) return '';
  return body.endsWith('\n') ? body : `${body}\n`;
}

/** 列出目录里和期望不一致的文件。 */
function diffDirectory(dir, expected) {
  /** @type {string[]} */
  const problems = [];
  const actual = new Set(listFiles(dir));
  for (const [name, content] of expected) {
    actual.delete(name);
    const filePath = join(dir, name);
    if (!existsSync(filePath)) {
      problems.push(`缺少 ${displayPath(filePath)}`);
      continue;
    }
    const onDisk = readFileSync(filePath, 'utf8').replace(/\r\n/g, '\n');
    if (onDisk !== content) problems.push(`不一致 ${displayPath(filePath)}`);
  }
  for (const name of actual) {
    problems.push(`多余 ${displayPath(join(dir, name))}`);
  }
  return problems;
}

/** 写出一个目录，返回被删掉的多余文件路径。 */
function writeDirectory(dir, expected) {
  mkdirSync(dir, { recursive: true });
  const actual = new Set(listFiles(dir));
  for (const [name, content] of expected) {
    actual.delete(name);
    writeFileSync(join(dir, name), content);
  }
  /** @type {string[]} */
  const removed = [];
  for (const name of actual) {
    const filePath = join(dir, name);
    unlinkSync(filePath);
    removed.push(displayPath(filePath));
  }
  return removed;
}

/** 只收集目录下一层的文件名。子目录算多余，避免把别的内容悄悄删掉。 */
function listFiles(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true }).map((entry) => {
    if (!entry.isFile()) {
      throw new Error(`${displayPath(join(dir, entry.name))} 不是文件，脚本不会删除目录`);
    }
    return entry.name;
  });
}

/** 报错用仓库相对路径，避免把本机绝对路径写进输出。 */
function displayPath(filePath) {
  const root = join(dirname(fileURLToPath(import.meta.url)), '..');
  const rel = relative(root, filePath);
  return rel && !rel.startsWith('..') ? rel.replaceAll('\\', '/') : filePath;
}

function isDirectRun() {
  const entry = process.argv[1];
  if (!entry) return false;
  return import.meta.url === pathToFileURL(entry).href;
}

function main() {
  const args = process.argv.slice(2);
  if (args.some((arg) => arg !== '--check')) {
    console.error('用法: node scripts/render-agent-rules.mjs [--check]');
    process.exit(1);
  }
  const root = join(dirname(fileURLToPath(import.meta.url)), '..');
  if (args.includes('--check')) {
    const problems = diffRuleOutputs(root);
    if (problems.length > 0) {
      console.error(problems.join('\n'));
      process.exit(1);
    }
    console.log('agent rules 与源文件一致');
    return;
  }
  const { count, removed } = writeRuleOutputs(root);
  const removedText = removed.length > 0 ? `，删除 ${removed.length} 个多余文件` : '';
  console.log(`已生成 ${count} 条规则${removedText}`);
}

if (isDirectRun()) main();
