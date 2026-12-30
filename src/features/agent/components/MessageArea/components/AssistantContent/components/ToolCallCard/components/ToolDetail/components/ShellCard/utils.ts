import type { ChatPart } from '../../../../../../../../../../types';

/** 执行命令的完整命令；审批到达前或审批前被拒绝时取自调用参数 */
export function shellCommand(part: ChatPart): string | undefined {
  if (part.approval?.kind === 'shell') return part.approval.command;
  if (!part.arguments) return undefined;
  try {
    const parsed: unknown = JSON.parse(part.arguments);
    if (parsed == null || typeof parsed !== 'object' || !('command' in parsed)) return undefined;
    const { command } = parsed;
    return typeof command === 'string' && command.trim() ? command : undefined;
  } catch {
    return undefined;
  }
}
