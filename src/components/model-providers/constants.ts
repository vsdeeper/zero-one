import type { ProvidersSettings, ReasoningLevelMapping, ReasoningTier } from './types';

export const DEFAULT_PROVIDERS_SETTINGS: ProvidersSettings = { items: [] };

/** 挡位选项顺序：官方档位 + 追加的任务级 off */
export const REASONING_TIERS: ReasoningTier[] = [
  'minimal',
  'low',
  'medium',
  'high',
  'xhigh',
  'max',
  'ultra',
  'off',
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

/** 全量 DeepSeek 映射表（接口展开 / 切档用） */
export const DEEPSEEK_REASONING_LEVELS: ReasoningLevelMapping[] = REASONING_TIERS.map((tier) => ({
  tier,
  apiValue: DEEPSEEK_REASONING_API_VALUES[tier],
}));

/** DeepSeek 开启推理时默认三档 */
export const DEEPSEEK_DEFAULT_REASONING_LEVELS: ReasoningLevelMapping[] =
  DEFAULT_REASONING_TIERS.map((tier) => ({
    tier,
    apiValue: DEEPSEEK_REASONING_API_VALUES[tier],
  }));

/** 未知模型回落时的默认上下文 / 输出上限 */
export const FALLBACK_CONTEXT_WINDOW = 128_000;
export const FALLBACK_MAX_OUTPUT_TOKENS = 8_192;
