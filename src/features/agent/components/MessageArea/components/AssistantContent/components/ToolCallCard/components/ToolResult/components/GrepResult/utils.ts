import type { ToolGrepGroup, ToolTextSegment } from '../../../../types';
import type { GrepListRow } from './types';

/** 把按文件分组的匹配展开成列表行，同一文件的行号宽度对齐。 */
export function toGrepRows(groups: ToolGrepGroup[]): GrepListRow[] {
  const rows: GrepListRow[] = [];
  for (const group of groups) {
    let maxDigits = 2;
    for (const match of group.matches) {
      maxDigits = Math.max(maxDigits, String(match.line).length);
    }
    const lineWidth = `${maxDigits}ch`;
    for (const match of group.matches) {
      rows.push({
        key: `${group.path}:${match.line}`,
        path: group.path,
        ...(group.openPath ? { openPath: group.openPath } : {}),
        totalMatches: group.matches.length,
        lineWidth,
        line: match.line,
        text: match.text,
      });
    }
  }
  return rows;
}

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** 只对简单字面量或 A|B 模式高亮，避免把任意 Rust 正则交给 JS 引擎触发回溯。 */
function simplePatternAlternatives(pattern: string | undefined): string[] | undefined {
  if (!pattern || /[[\](){}*+?^$.\\]/.test(pattern)) return undefined;
  const alternatives = pattern
    .split('|')
    .filter(Boolean)
    .sort((left, right) => right.length - left.length);
  return alternatives.length > 0 ? alternatives : undefined;
}

export function highlightGrepText(
  text: string,
  pattern: string | undefined,
  caseInsensitive: boolean,
): ToolTextSegment[] {
  if (!text) return [];
  const alternatives = simplePatternAlternatives(pattern);
  if (!alternatives) return [{ text }];
  const matcher = new RegExp(
    alternatives.map(escapeRegExp).join('|'),
    caseInsensitive ? 'gi' : 'g',
  );
  const segments: ToolTextSegment[] = [];
  let cursor = 0;
  for (const matched of text.matchAll(matcher)) {
    const value = matched[0];
    if (!value) continue;
    const index = matched.index ?? 0;
    if (index > cursor) segments.push({ text: text.slice(cursor, index) });
    segments.push({ text: value, highlight: true });
    cursor = index + value.length;
  }
  if (cursor < text.length) segments.push({ text: text.slice(cursor) });
  return segments.length > 0 ? segments : [{ text }];
}
