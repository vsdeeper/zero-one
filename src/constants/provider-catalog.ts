/** 内置供应商目录项：供添加下拉与请求基址，不自动写入 settings */
export type ProviderCatalogItem = {
  id: string;
  label: string;
  baseUrl: string;
  supportsListModels: boolean;
};

/** 首版仅 DeepSeek；后续加供应商只扩此表 */
export const PROVIDER_CATALOG: ProviderCatalogItem[] = [
  {
    id: 'deepseek',
    label: 'DeepSeek API',
    baseUrl: 'https://api.deepseek.com',
    supportsListModels: true,
  },
];

export function getProviderCatalogItem(id: string): ProviderCatalogItem | undefined {
  return PROVIDER_CATALOG.find((item) => item.id === id);
}
