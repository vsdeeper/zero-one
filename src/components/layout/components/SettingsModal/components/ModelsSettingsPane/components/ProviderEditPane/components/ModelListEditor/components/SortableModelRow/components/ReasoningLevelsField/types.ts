import type { ProviderModel } from '@/types/provider';

export type ReasoningLevelsFieldProps = {
  listName: string;
  fieldName: number;
  providerId?: string;
  reasoningLevels: ProviderModel['reasoningLevels'] | undefined;
  effortSupportedLevels?: ProviderModel['effortSupportedLevels'];
};
