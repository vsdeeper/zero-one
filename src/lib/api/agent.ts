import { Channel, invoke } from '@tauri-apps/api/core';
import type { AgentEventDto } from './bindings/AgentEventDto';
import type { AgentStartRequestDto } from './bindings/AgentStartRequestDto';
import type { AgentSteerOutcome } from './bindings/AgentSteerOutcome';
import type { AgentSteerRequestDto } from './bindings/AgentSteerRequestDto';
import { call, Command, IpcError, toErrorMessage } from './ipc';

export type { AgentEventDto, AgentStartRequestDto, AgentSteerOutcome, AgentSteerRequestDto };

function toIpcError(error: unknown): IpcError {
  if (error && typeof error === 'object' && 'code' in error) {
    const code = (error as { code?: unknown }).code;
    return new IpcError(
      toErrorMessage(error),
      typeof code === 'string' ? (code as IpcError['code']) : null,
    );
  }
  return new IpcError(toErrorMessage(error), null);
}

/** 启动一轮流式对话；事件经 Channel 回调，命令在本轮结束后返回 */
export async function startAgent(
  request: AgentStartRequestDto,
  onEvent: (event: AgentEventDto) => void,
): Promise<void> {
  const channel = new Channel<AgentEventDto>(onEvent);
  try {
    await invoke(Command.AgentStart, { request, channel });
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 执行中插话；本轮已结束时开始新的一轮，事件经 Channel 回调 */
export async function steerAgent(
  request: AgentSteerRequestDto,
  onEvent: (event: AgentEventDto) => void,
): Promise<AgentSteerOutcome> {
  const channel = new Channel<AgentEventDto>(onEvent);
  try {
    return await invoke<AgentSteerOutcome>(Command.AgentSteer, { request, channel });
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 取消指定会话的指定轮次；启动尚未登记时由后端记下 */
export function cancelAgent(sessionId: string, turnId: number): Promise<void> {
  return call<void>(Command.AgentCancel, { sessionId, turnId });
}
