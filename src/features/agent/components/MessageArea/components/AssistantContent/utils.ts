import type { ChatPart } from '../../../../types';
import {
  DURATION_UNITS,
  TOOL_RESULT_BODY_PADDING_VAR_SUFFIX,
  TOOL_RESULT_MAX_HEIGHT,
} from './constants';
import type { DurationValue } from './types';

/** 耗时从毫秒起逐级进位到秒、分钟、小时，按整数显示 */
export function formatElapsed(ms: number, level = 0): DurationValue {
  const { unit, next } = DURATION_UNITS[level]!;
  const value = Math.max(0, ms);
  // 按取整后的值判断进位，避免出现 60 秒这类结果
  const duration = Math.round(value);
  if (next != null && duration >= next) return formatElapsed(value / next, level + 1);
  return { duration, unit };
}

/** 思考段用时：进行中和结束后都显示，进行中按当前时间累计；进行中的状态由标题闪动表示 */
export function formatThinkDuration(part: ChatPart, now: number): DurationValue {
  return formatElapsed((part.endedAt ?? now) - part.startedAt);
}

/** 思考段标题文案：进行中和结束后都显示用时 */
export function formatThinkTitle(part: ChatPart, now: number): string {
  const { duration, unit } = formatThinkDuration(part, now);
  return `思考了 ${duration}${unit}`;
}

/**
 * 过程段：思考、工具调用，以及后面还有工具调用的正文。
 * 工具调用之前或工具调用之间的正文属于执行过程，外层折叠时一并收起；
 * 最后一次工具调用之后的正文是答复，始终展示。
 */
export function isProcessPart(parts: ChatPart[], index: number): boolean {
  const part = parts[index];
  if (!part) return false;
  if (part.kind !== 'text') return true;
  return parts.slice(index + 1).some((item) => item.kind === 'tool');
}

/** 答复正文是否已经开始输出：最后一段过程之后出现非空正文 */
export function hasAnswerBody(parts: ChatPart[]): boolean {
  return parts.some(
    (part, index) =>
      part.kind === 'text' && part.text.trim() !== '' && !isProcessPart(parts, index),
  );
}

function findCssVariable(rules: CSSRuleList, suffix: string): string | undefined {
  for (const rule of Array.from(rules)) {
    if (rule instanceof CSSStyleRule) {
      for (const property of Array.from(rule.style)) {
        if (property.startsWith('--') && property.endsWith(suffix)) {
          const value = rule.style.getPropertyValue(property).trim();
          if (value) return value;
        }
      }
    }
    if ('cssRules' in rule) {
      const nested = findCssVariable((rule as CSSGroupingRule).cssRules, suffix);
      if (nested) return nested;
    }
  }
  return undefined;
}

function findComputedCssVariable(element: HTMLElement, suffix: string): string | undefined {
  const style = getComputedStyle(element);
  for (const property of Array.from(style)) {
    if (property.startsWith('--') && property.endsWith(suffix)) {
      const value = style.getPropertyValue(property).trim();
      if (value) return value;
    }
  }
  return undefined;
}

/**
 * 读取小尺寸卡片内容区的单侧内边距。
 * 组件级变量挂在卡片根节点上；测试环境的计算样式读不到自定义属性，再从样式表里取声明值。
 */
function readCardBodyPadding(element: HTMLElement | null): number | undefined {
  if (element) {
    const computed = findComputedCssVariable(element, TOOL_RESULT_BODY_PADDING_VAR_SUFFIX);
    if (computed) {
      const parsed = Number.parseFloat(computed);
      if (Number.isFinite(parsed)) return parsed;
    }
  }
  for (const sheet of Array.from(document.styleSheets)) {
    let rules: CSSRuleList;
    try {
      rules = sheet.cssRules;
    } catch {
      continue;
    }
    const value = findCssVariable(rules, TOOL_RESULT_BODY_PADDING_VAR_SUFFIX);
    if (value) {
      const parsed = Number.parseFloat(value);
      if (Number.isFinite(parsed)) return parsed;
    }
  }
  return undefined;
}

/**
 * 结果区可用高度：从约定的卡片内容区最大高度中扣掉上下内边距，由列表、文件和原文各自滚动。
 * 内边距取自卡片的 CSS 变量；读不到时不限制高度。
 */
export function getToolResultBodyHeight(element: HTMLElement | null): number | undefined {
  const padding = readCardBodyPadding(element);
  if (padding == null) return undefined;
  return TOOL_RESULT_MAX_HEIGHT - padding * 2;
}
