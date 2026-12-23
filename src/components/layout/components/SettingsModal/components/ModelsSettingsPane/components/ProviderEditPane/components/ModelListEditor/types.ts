export type ModelListExpandSignal = {
  /** 每次校验失败递增，保证相同下标也能再次触发展开 */
  nonce: number;
  /** Form.List 行下标（与 errorFields[].name[1] 一致） */
  fieldIndexes: number[];
};

export type ModelListEditorProps = {
  /** Form.List 字段名，须放在同一 Form 内 */
  name?: string;
  /** 当前供应商，用于档位 API 映射 */
  providerId?: string;
  /** 保存校验失败时由外层传入，展开出错行 */
  expandSignal?: ModelListExpandSignal | null;
};
