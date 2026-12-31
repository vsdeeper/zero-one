import type { WorkspaceDto } from '@/lib/api';

export type WorkspaceListProps = {
  workspaces: WorkspaceDto[];
  selectedId?: string;
  onSelect: (id: string) => void;
  onAdd: () => void;
  onRelocate: (id: string) => void;
  onRemove: (id: string) => void;
};
