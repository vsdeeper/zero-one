export type ProviderEditPaneProps = {
  /** null = 添加模式 */
  editingId: string | null;
  onClose: () => void;
};

export type FinishFailedInfo = {
  errorFields: { name: (string | number)[] }[];
};
