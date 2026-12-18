import type { ListedProviderModel } from '@/types/provider';
import {
  DEFAULT_REASONING_LEVELS,
  DEEPSEEK_DEFAULT_REASONING_LEVELS,
  DEEPSEEK_REASONING_API_VALUES,
  DEEPSEEK_REASONING_LEVELS,
  FALLBACK_CONTEXT_WINDOW,
  FALLBACK_MAX_OUTPUT_TOKENS,
  REASONING_TIERS,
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

/**
 * 将供应商 effort 档位映射为应用内 reasoningLevels。
 * DeepSeek：按映射表展开应用档位，并只保留 apiValue 落在接口支持集内的项（另附 off）。
 */
export function mapEffortLevelsToReasoning(
  levels: string[] | null | undefined,
  providerId?: string,
): ReasoningLevelMapping[] {
  if (!levels?.length) return [];

  if (providerId === 'deepseek') {
    const supported = new Set(
      levels.map((item) => item.trim().toLowerCase()).filter((item) => item.length > 0),
    );
    return DEEPSEEK_REASONING_LEVELS.filter(
      (item) => item.tier === 'off' || supported.has(item.apiValue),
    ).map((item) => ({ ...item }));
  }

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

  // 任务级 off：接口通常不含，末尾补一条
  if (!seen.has('off')) {
    mappings.push({ tier: 'off', apiValue: resolveReasoningApiValue('off', providerId) });
  }
  return mappings;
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

  return {
    id: listed.id,
    displayName: listed.name?.trim() || listed.id,
    contextWindow: listed.contextWindow ?? FALLBACK_CONTEXT_WINDOW,
    maxOutputTokens: listed.maxOutputTokens ?? FALLBACK_MAX_OUTPUT_TOKENS,
    inputTypes: listed.inputModalities ? mapInputModalities(listed.inputModalities) : ['text'],
    reasoningEnabled: false,
    reasoningLevels,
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

function isOptionalNumber(value: unknown): value is number | null {
  return value === null || typeof value === 'number';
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
  if (!isOptionalNumber(candidate.contextWindow) || !isOptionalNumber(candidate.maxOutputTokens)) {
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

  return {
    id: candidate.id,
    displayName: candidate.displayName,
    contextWindow: candidate.contextWindow,
    maxOutputTokens: candidate.maxOutputTokens,
    inputTypes,
    reasoningEnabled: candidate.reasoningEnabled,
    reasoningLevels,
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
