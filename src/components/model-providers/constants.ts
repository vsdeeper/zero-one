import type { ProvidersSettings, ReasoningLevelMapping, ReasoningTier } from './types';

export const DEFAULT_PROVIDERS_SETTINGS: ProvidersSettings = { items: [] };

/** 挡位选项顺序：任务级 off 在前，其后为官方档位 */
export const REASONING_TIERS: ReasoningTier[] = [
  'off',
  'minimal',
  'low',
  'medium',
  'high',
  'xhigh',
  'max',
  'ultra',
];

/** 开启推理时默认展示的三档 */
const DEFAULT_REASONING_TIERS = [
  'low',
  'medium',
  'high',
] as const satisfies readonly ReasoningTier[];

/** 通用默认：低 / 中 / 高，apiValue 与档位同名 */
export const DEFAULT_REASONING_LEVELS: ReasoningLevelMapping[] = DEFAULT_REASONING_TIERS.map(
  (tier) => ({
    tier,
    apiValue: tier,
  }),
);

/** DeepSeek：请求传入的 effort → 实际映射 effort */
export const DEEPSEEK_REASONING_API_VALUES: Record<ReasoningTier, string> = {
  minimal: 'low',
  low: 'low',
  medium: 'high',
  high: 'high',
  xhigh: 'high',
  max: 'max',
  ultra: 'max',
  off: 'off',
};

/** DeepSeek 开启推理时默认三档 */
export const DEEPSEEK_DEFAULT_REASONING_LEVELS: ReasoningLevelMapping[] =
  DEFAULT_REASONING_TIERS.map((tier) => ({
    tier,
    apiValue: DEEPSEEK_REASONING_API_VALUES[tier],
  }));

/** 未知模型回落时的默认上下文 / 输出上限 */
export const FALLBACK_CONTEXT_WINDOW = 128_000;
export const FALLBACK_MAX_OUTPUT_TOKENS = 8_192;

/** 设置页按 K 填写，1K = 1024 token */
export const TOKEN_K = 1024;

/** 换成 token 后仍是安全整数的最大 K */
export const MAX_TOKEN_K = (() => {
  let k = Math.floor(Number.MAX_SAFE_INTEGER / TOKEN_K);
  while (k > 0 && !Number.isSafeInteger(k * TOKEN_K)) k -= 1;
  return k;
})();
