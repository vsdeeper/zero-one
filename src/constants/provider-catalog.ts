import type { ProviderCatalogItemDto } from '@/lib/api/bindings/ProviderCatalogItemDto';
import { PROVIDER_CATALOG } from './generated/providerCatalog';

/** 内置供应商目录项：供添加下拉与能力判断，不自动写入 settings；请求地址由后端解析 */
export type ProviderCatalogItem = ProviderCatalogItemDto;

export { PROVIDER_CATALOG };

export function getProviderCatalogItem(id: string): ProviderCatalogItem | undefined {
  return PROVIDER_CATALOG.find((item) => item.id === id);
}
