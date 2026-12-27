import type { ToolGrepGroup, ToolTextSegment } from '../../../../types';
import type { GrepListRow, SlicedGrepRows } from './types';

/** 只保留当前批次的匹配项，文件头仍显示该文件的完整匹配数量。 */
export function sliceGrepRows(groups: ToolGrepGroup[], limit: number): SlicedGrepRows {
  const total = groups.reduce((sum, group) => sum + group.matches.length, 0);
  let remainingLimit = Math.max(0, limit);
  const rows: GrepListRow[] = [];
  for (const group of groups) {
    if (remainingLimit === 0) break;
    const matches = group.matches.slice(0, remainingLimit);
    if (matches.length === 0) continue;
    remainingLimit -= matches.length;
    let maxDigits = 2;
    for (const match of group.matches) {
      maxDigits = Math.max(maxDigits, String(match.line).length);
    }
    const lineWidth = `${maxDigits}ch`;
    for (const match of matches) {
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
  return {
    rows,
    remaining: Math.max(0, total - limit),
  };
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
