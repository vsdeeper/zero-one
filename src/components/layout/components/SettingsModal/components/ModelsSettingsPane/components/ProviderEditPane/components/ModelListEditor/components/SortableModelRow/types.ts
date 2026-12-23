import type { FormListFieldData } from 'antd/es/form/FormList';

export type SortableModelRowProps = {
  listName: string;
  providerId?: string;
  field: FormListFieldData;
  expanded: boolean;
  onToggle: () => void;
  onRemove: () => void;
};
