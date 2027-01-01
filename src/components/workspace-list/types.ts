import type { WorkspaceDto } from '@/lib/api';

export type WorkspaceListProps = {
  workspaces: WorkspaceDto[];
  selectedId?: string;
  overviewActive: boolean;
  onSelectOverview: () => void;
  onSelect: (id: string) => void;
  onAdd: () => void;
  onRelocate: (id: string) => void;
  onArchive: (id: string) => void;
  onRemove: (id: string) => void;
};
