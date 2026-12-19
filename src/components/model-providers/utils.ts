import type { ListedProviderModel } from '@/types/provider';
import {
  DEFAULT_REASONING_LEVELS,
  DEEPSEEK_DEFAULT_REASONING_LEVELS,
  DEEPSEEK_REASONING_API_VALUES,
  FALLBACK_CONTEXT_WINDOW,
  FALLBACK_MAX_OUTPUT_TOKENS,
  MAX_TOKEN_K,
  REASONING_TIERS,
  TOKEN_K,
} from './constants';
import type {
  ModelInputType,
  ProviderEntry,
  ProviderModel,
  ProvidersSettings,
  ReasoningLevelMapping,
  ReasoningTier,
} from './types';

/** 按供应商解析档位对应的 API 参数值 */
export function resolveReasoningApiValue(tier: ReasoningTier, providerId?: string): string {
  if (providerId === 'deepseek') return DEEPSEEK_REASONING_API_VALUES[tier];
  return tier;
}

/** 开启推理时的默认档位副本（低 / 中 / 高），避免多行共享同一数组引用 */
export function createDefaultReasoningLevels(providerId?: string): ReasoningLevelMapping[] {
  const source =
    providerId === 'deepseek' ? DEEPSEEK_DEFAULT_REASONING_LEVELS : DEFAULT_REASONING_LEVELS;
  return source.map((item) => ({ ...item }));
}

function isReasoningTier(value: string): value is ReasoningTier {
  return (REASONING_TIERS as string[]).includes(value);
}

/** 任务级 off 固定排在档位列表最前 */
export function withOffLevelFirst(
  levels: ReasoningLevelMapping[] | undefined,
): ReasoningLevelMapping[] {
  if (!levels?.length) return levels ?? [];
  const offIndex = levels.findIndex((item) => item.tier === 'off');
  if (offIndex <= 0) return levels;
  const next = [...levels];
  const [off] = next.splice(offIndex, 1);
  next.unshift(off);
  return next;
}

/**
 * 将供应商 effort 档位映射为应用内 reasoningLevels。
 * 只保留接口实际返回且属于应用档位的项，开头补任务级 off。
 */
export function mapEffortLevelsToReasoning(
  levels: string[] | null | undefined,
  providerId?: string,
): ReasoningLevelMapping[] {
  if (!levels?.length) return [];

  const mappings: ReasoningLevelMapping[] = [];
  const seen = new Set<ReasoningTier>();

  for (const level of levels) {
    const normalized = level.trim().toLowerCase();
    if (!isReasoningTier(normalized) || seen.has(normalized)) continue;
    seen.add(normalized);
    mappings.push({
      tier: normalized,
      apiValue: resolveReasoningApiValue(normalized, providerId),
    });
  }

  // 任务级 off：接口通常不含，补一条并放最前
  if (!seen.has('off')) {
    mappings.unshift({ tier: 'off', apiValue: resolveReasoningApiValue('off', providerId) });
  }
  return withOffLevelFirst(mappings);
}

/** 档位下拉：有接口支持集时只保留其中的应用档位并附 off，否则回落全量 */
export function listSelectableReasoningTiers(supportedLevels?: string[] | null): ReasoningTier[] {
  if (!supportedLevels?.length) return [...REASONING_TIERS];

  const allowed = new Set<ReasoningTier>(['off']);
  for (const level of supportedLevels) {
    const normalized = level.trim().toLowerCase();
    if (isReasoningTier(normalized)) allowed.add(normalized);
  }
  return REASONING_TIERS.filter((tier) => allowed.has(tier));
}

/** token 须为正的安全整数，且能按整 K 展示 */
export function isTokenCount(value: unknown): value is number {
  return (
    typeof value === 'number' && Number.isSafeInteger(value) && value > 0 && value % TOKEN_K === 0
  );
}

function isOptionalTokenCount(value: unknown): value is number | null {
  return value === null || isTokenCount(value);
}

/** 接口上限仅在可按整 K 使用时记下 */
export function asListedTokenLimit(value: number | null | undefined): number | undefined {
  return isTokenCount(value) ? value : undefined;
}

/** 落盘 token → 设置页 K */
export function tokensToK(tokens: number | null | undefined): number | null {
  if (tokens == null) return null;
  return tokens / TOKEN_K;
}

/** 设置页 K → 落盘 token */
export function kToTokens(k: number | null | undefined): number | null {
  if (k == null) return null;
  return k * TOKEN_K;
}

/** 输入框上限：有接口值用接口 K，否则用安全整数对应的最大 K */
export function resolveTokenInputMaxK(listedLimit?: number | null): number {
  return isTokenCount(listedLimit) ? listedLimit / TOKEN_K : MAX_TOKEN_K;
}

function clampToListedLimit(value: number | null, listedLimit?: number): number | null {
  if (value == null || listedLimit == null) return value;
  return value > listedLimit ? listedLimit : value;
}

/** 再次拉取时刷新接口上限；当前值超过新上限则夹回去 */
export function refreshListedTokenLimits(
  existing: ProviderModel,
  listed: ListedProviderModel,
): ProviderModel {
  const listedContextWindow = asListedTokenLimit(listed.contextWindow);
  const listedMaxOutputTokens = asListedTokenLimit(listed.maxOutputTokens);
  const next: ProviderModel = {
    ...existing,
    contextWindow: clampToListedLimit(existing.contextWindow, listedContextWindow),
    maxOutputTokens: clampToListedLimit(existing.maxOutputTokens, listedMaxOutputTokens),
  };
  if (listedContextWindow !== undefined) next.listedContextWindow = listedContextWindow;
  else delete next.listedContextWindow;
  if (listedMaxOutputTokens !== undefined) next.listedMaxOutputTokens = listedMaxOutputTokens;
  else delete next.listedMaxOutputTokens;
  return next;
}

function mapInputModalities(modalities: string[] | null | undefined): ModelInputType[] {
  if (!modalities?.length) return ['text'];
  const result: ModelInputType[] = [];
  for (const item of modalities) {
    if ((item === 'text' || item === 'image') && !result.includes(item)) {
      result.push(item);
    }
  }
  return result.length > 0 ? result : ['text'];
}

/** 新勾选模型预填：接口字段 → 最小回落；reasoningEnabled 恒为 false */
export function buildProviderModelFromListed(
  listed: ListedProviderModel,
  providerId: string,
): ProviderModel {
  const reasoningLevels =
    listed.effortSupportedLevels && listed.effortSupportedLevels.length > 0
      ? mapEffortLevelsToReasoning(listed.effortSupportedLevels, providerId)
      : [];
  const listedContextWindow = asListedTokenLimit(listed.contextWindow);
  const listedMaxOutputTokens = asListedTokenLimit(listed.maxOutputTokens);

  return {
    id: listed.id,
    displayName: listed.name?.trim() || listed.id,
    contextWindow: listedContextWindow ?? FALLBACK_CONTEXT_WINDOW,
    maxOutputTokens: listedMaxOutputTokens ?? FALLBACK_MAX_OUTPUT_TOKENS,
    inputTypes: listed.inputModalities ? mapInputModalities(listed.inputModalities) : ['text'],
    reasoningEnabled: false,
    reasoningLevels,
    effortSupportedLevels: listed.effortSupportedLevels ?? null,
    ...(listedContextWindow !== undefined ? { listedContextWindow } : {}),
    ...(listedMaxOutputTokens !== undefined ? { listedMaxOutputTokens } : {}),
  };
}

/** 手动添加的空模型行：不预填 id / 名称 / token 上限 */
export function createBlankProviderModel(): ProviderModel {
  return {
    id: '',
    displayName: '',
    contextWindow: null,
    maxOutputTokens: null,
    inputTypes: ['text'],
    reasoningEnabled: false,
    reasoningLevels: [],
  };
}

function normalizeEffortSupportedLevels(value: unknown): string[] | null | undefined {
  if (value === undefined) return undefined;
  if (value === null) return null;
  if (!Array.isArray(value)) return undefined;
  return value.filter((item): item is string => typeof item === 'string');
}

/** listed 上限：缺省忽略，null 表示无上限，其余须为合法 token 数 */
function normalizeListedTokenLimit(value: unknown): number | null | undefined | 'invalid' {
  if (value === undefined) return undefined;
  if (value === null) return null;
  return isTokenCount(value) ? value : 'invalid';
}

function isReasoningLevelMapping(value: unknown): value is ReasoningLevelMapping {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Record<string, unknown>;
  return (
    typeof candidate.tier === 'string' &&
    isReasoningTier(candidate.tier) &&
    typeof candidate.apiValue === 'string'
  );
}

/**
 * 将表单/磁盘上的模型补全为完整结构。
 * 缺 reasoningLevels 时补 []。
 */
export function normalizeProviderModel(value: unknown): ProviderModel | null {
  if (!value || typeof value !== 'object') return null;
  const candidate = value as Record<string, unknown>;
  if (typeof candidate.id !== 'string' || typeof candidate.displayName !== 'string') return null;
  if (
    !isOptionalTokenCount(candidate.contextWindow) ||
    !isOptionalTokenCount(candidate.maxOutputTokens)
  ) {
    return null;
  }
  if (!Array.isArray(candidate.inputTypes) || typeof candidate.reasoningEnabled !== 'boolean') {
    return null;
  }

  const inputTypes = candidate.inputTypes.filter(
    (item): item is ModelInputType => item === 'text' || item === 'image',
  );
  if (inputTypes.length === 0) return null;

  const reasoningLevels = Array.isArray(candidate.reasoningLevels)
    ? candidate.reasoningLevels.filter(isReasoningLevelMapping)
    : [];
  const effortSupportedLevels = normalizeEffortSupportedLevels(candidate.effortSupportedLevels);
  const listedContextWindow = normalizeListedTokenLimit(candidate.listedContextWindow);
  const listedMaxOutputTokens = normalizeListedTokenLimit(candidate.listedMaxOutputTokens);
  if (listedContextWindow === 'invalid' || listedMaxOutputTokens === 'invalid') return null;

  return {
    id: candidate.id,
    displayName: candidate.displayName,
    contextWindow: candidate.contextWindow,
    maxOutputTokens: candidate.maxOutputTokens,
    inputTypes,
    reasoningEnabled: candidate.reasoningEnabled,
    reasoningLevels: withOffLevelFirst(reasoningLevels),
    ...(effortSupportedLevels !== undefined ? { effortSupportedLevels } : {}),
    ...(listedContextWindow !== undefined ? { listedContextWindow } : {}),
    ...(listedMaxOutputTokens !== undefined ? { listedMaxOutputTokens } : {}),
  };
}

export function isProviderModel(value: unknown): value is ProviderModel {
  return normalizeProviderModel(value) !== null;
}

export function isProviderEntry(value: unknown): value is { id: string; models: unknown } {
  if (!value || typeof value !== 'object') return false;
  const candidate = value as Record<string, unknown>;
  return typeof candidate.id === 'string' && 'models' in candidate;
}

/** 解析 settings.providers；缺档位等可补全字段时修复，结构彻底坏掉则返回 null */
export function normalizeProvidersSettings(value: unknown): ProvidersSettings | null {
  if (!value || typeof value !== 'object') return null;
  const items = (value as Record<string, unknown>).items;
  if (!Array.isArray(items)) return null;

  const nextItems: ProviderEntry[] = [];
  for (const item of items) {
    if (!isProviderEntry(item)) continue;
    // 旧数据 models: null 表示曾用「目录默认」，现已取消该概念，回落为空列表
    if (item.models === null) {
      nextItems.push({ id: item.id, models: [] });
      continue;
    }
    if (!Array.isArray(item.models)) continue;
    const models = item.models
      .map((model) => normalizeProviderModel(model))
      .filter((model): model is ProviderModel => model !== null);
    nextItems.push({ id: item.id, models });
  }
  return { items: nextItems };
}
