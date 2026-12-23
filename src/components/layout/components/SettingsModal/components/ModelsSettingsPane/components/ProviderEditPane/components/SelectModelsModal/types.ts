import type { ListedProviderModel } from '@/types/provider';

export type SelectModelsModalProps = {
  open: boolean;
  models: ListedProviderModel[];
  /** 当前已选模型 id；与可用列表无交集时默认全选 */
  initialSelectedIds: string[];
  onCancel: () => void;
  onConfirm: (selectedIds: string[]) => void;
};
