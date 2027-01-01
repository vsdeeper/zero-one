import type { AgentUsageDto } from '@/lib/api';

export type UsageBarProps = {
  usage?: AgentUsageDto;
  /** 工作区当前 git 分支；没有分支时不展示 */
  branch?: string;
};
