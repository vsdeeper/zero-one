import type { WorkspaceDto } from '@/lib/api';

export type WorkspaceBarProps = {
  workspaces: WorkspaceDto[];
  selectedId: string | undefined;
  disabled: boolean;
  onSelect: (id: string | undefined) => void;
  onAdd: () => void;
  onRelocate: (id: string) => void;
  onRemove: (id: string) => void;
  onRefresh: () => void;
};
