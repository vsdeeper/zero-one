import { useNow } from '../../../../hooks/use-now';
import { formatElapsed } from '../../../../utils';
import DurationText from '../../../DurationText';
import type { ToolDurationProps } from './types';

/** 工具调用耗时：执行中实时累计，单独刷新以免整张卡片跟着重新渲染 */
export default function ToolDuration({ part }: ToolDurationProps) {
  const now = useNow(part.endedAt == null);
  return <DurationText {...formatElapsed((part.endedAt ?? now) - part.startedAt)} />;
}
