import type { AgentUsageDto, RunMode } from '@/lib/api';
import type { ChatCascaderOption } from '../../types';

export type SenderAreaProps = {
  running: boolean;
  mode: RunMode;
  /** 没有可用模型或当前工作区不可用，或会话尚未打开完成 */
  inputDisabled: boolean;
  /** 打开完成前禁用取消等操作 */
  sessionReady?: boolean;
  unavailable: boolean;
  hasModels: boolean;
  cascaderOptions: ChatCascaderOption[];
  cascaderValue: string[] | undefined;
  onCascaderChange: (path: string[] | undefined) => void;
  onModeChange: (mode: RunMode) => void;
  /** 返回是否已收下这次输入 */
  onSend: (input: string) => Promise<boolean>;
  onCancel: () => Promise<void>;
  usage?: AgentUsageDto;
};
