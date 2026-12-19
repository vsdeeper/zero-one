/** 应用内统一推理档位；off 为任务级无思考，与功能开关不同 */
export type ReasoningTier =
  'minimal' | 'low' | 'medium' | 'high' | 'xhigh' | 'max' | 'ultra' | 'off';

export type ReasoningLevelMapping = {
  tier: ReasoningTier;
  apiValue: string;
};

export type ModelInputType = 'text' | 'image';

export type ProviderModel = {
  id: string;
  displayName: string;
  /** 手动添加时可空，选用时再回落默认；落盘单位为 token */
  contextWindow: number | null;
  maxOutputTokens: number | null;
  inputTypes: ModelInputType[];
  /** false = 功能级关闭推理；true = 可按档位选强度 */
  reasoningEnabled: boolean;
  reasoningLevels: ReasoningLevelMapping[];
  /** 接口返回的 effort 支持集；有值时档位选项按此筛选 */
  effortSupportedLevels?: string[] | null;
  /** 接口返回的上下文窗口上限（token）；有值时设置页不能超过它 */
  listedContextWindow?: number | null;
  /** 接口返回的最大输出上限（token）；有值时设置页不能超过它 */
  listedMaxOutputTokens?: number | null;
};

export type ProviderEntry = {
  id: string;
  models: ProviderModel[];
};

export type ProvidersSettings = {
  items: ProviderEntry[];
};

/** 获取可用模型 IPC 列表项（字段除 id 外均可缺省） */
export type ListedProviderModel = {
  id: string;
  name?: string | null;
  contextWindow?: number | null;
  maxOutputTokens?: number | null;
  inputModalities?: string[] | null;
  effortSupportedLevels?: string[] | null;
  effortDefaultLevel?: string | null;
};
