import type { AgentUsageDto, OccupancyDto } from '@/lib/api';

export function formatTokens(value: number): string {
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(1)}M`;
  if (value >= 1000) return `${(value / 1000).toFixed(1)}K`;
  return String(value);
}

export function cacheHitRate(usage: AgentUsageDto): string {
  const hit = usage.totals.cacheHitTokens;
  const miss = usage.totals.cacheMissTokens;
  if (hit == null || miss == null) return '未知';
  const total = hit + miss;
  if (total === 0) return '未知';
  return `${Math.round((hit / total) * 100)}%`;
}

export function occupancyPercent(usage: AgentUsageDto): string | undefined {
  if (usage.inputTokens == null || !usage.contextWindow) return undefined;
  return `${Math.round((usage.inputTokens / usage.contextWindow) * 100)}%`;
}

export function occupancyRows(
  occupancy: OccupancyDto,
): { key: string; label: string; value: number }[] {
  return [
    { key: 'system', label: '系统提示词', value: occupancy.system },
    { key: 'runtime', label: '运行上下文', value: occupancy.runtime },
    { key: 'tool', label: '工具', value: occupancy.tool },
    { key: 'conversation', label: '对话消息', value: occupancy.conversation },
    { key: 'reasoning', label: '思考', value: occupancy.reasoning },
    { key: 'summary', label: '摘要', value: occupancy.summary },
    { key: 'taskList', label: '任务清单', value: occupancy.taskList },
  ].filter((row) => row.value > 0);
}
