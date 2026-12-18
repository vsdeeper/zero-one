import type { ListedProviderModel } from '@/types/provider';
import type { ListProviderModelsRequestDto } from './bindings/ListProviderModelsRequestDto';
import type { ListProviderModelsResultDto } from './bindings/ListProviderModelsResultDto';
import type { ListedProviderModelDto } from './bindings/ListedProviderModelDto';
import { call, Command } from './ipc';

export type { ListedProviderModelDto, ListProviderModelsRequestDto, ListProviderModelsResultDto };

function toListedProviderModel(dto: ListedProviderModelDto): ListedProviderModel {
  return {
    id: dto.id,
    name: dto.name,
    contextWindow: dto.contextWindow == null ? null : Number(dto.contextWindow),
    maxOutputTokens: dto.maxOutputTokens == null ? null : Number(dto.maxOutputTokens),
    inputModalities: dto.inputModalities ?? null,
    effortSupportedLevels: dto.effortSupportedLevels ?? null,
    effortDefaultLevel: dto.effortDefaultLevel ?? null,
  };
}

/** 保存供应商 API Key 到系统凭据库 */
export function setProviderSecret(providerId: string, secret: string): Promise<void> {
  return call<void>(Command.SetProviderSecret, { providerId, secret });
}

/** 是否已配置密钥（不回传明文） */
export function hasProviderSecret(providerId: string): Promise<boolean> {
  return call<boolean>(Command.HasProviderSecret, { providerId });
}

/** 删除供应商 API Key */
export function deleteProviderSecret(providerId: string): Promise<void> {
  return call<void>(Command.DeleteProviderSecret, { providerId });
}

/** 拉取供应商可用模型（Rust 代发；可传表单临时 Key，否则读凭据库） */
export async function listProviderModels(
  request: ListProviderModelsRequestDto,
): Promise<ListedProviderModel[]> {
  const result = await call<ListProviderModelsResultDto>(Command.ListProviderModels, { request });
  return result.models.map(toListedProviderModel);
}
