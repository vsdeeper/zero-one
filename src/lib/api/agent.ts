import { Channel, invoke } from '@tauri-apps/api/core';
import type { AgentEventDto } from './bindings/AgentEventDto';
import type { AgentExecutePlanRequestDto } from './bindings/AgentExecutePlanRequestDto';
import type { AgentStartRequestDto } from './bindings/AgentStartRequestDto';
import type { AgentSteerOutcome } from './bindings/AgentSteerOutcome';
import type { AgentSteerRequestDto } from './bindings/AgentSteerRequestDto';
import type { PlanDetailDto } from './bindings/PlanDetailDto';
import type { PlanDto } from './bindings/PlanDto';
import type { RunMode } from './bindings/RunMode';
import { call, Command, IpcError, toErrorMessage } from './ipc';

export type {
  AgentEventDto,
  AgentExecutePlanRequestDto,
  AgentStartRequestDto,
  AgentSteerOutcome,
  AgentSteerRequestDto,
  PlanDetailDto,
  PlanDto,
  RunMode,
};

export type AgentTurnInput = AgentStartRequestDto & { mode?: RunMode };
export type AgentSteerInput = AgentSteerRequestDto & { mode?: RunMode };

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
  input: AgentTurnInput,
  onEvent: (event: AgentEventDto) => void,
): Promise<void> {
  const { mode, ...request } = input;
  const channel = new Channel<AgentEventDto>(onEvent);
  try {
    await invoke(
      Command.AgentStart,
      mode && mode !== 'execute' ? { request, channel, mode } : { request, channel },
    );
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 执行中插话；本轮已结束时开始新的一轮，事件经 Channel 回调 */
export async function steerAgent(
  input: AgentSteerInput,
  onEvent: (event: AgentEventDto) => void,
): Promise<AgentSteerOutcome> {
  const { mode, ...request } = input;
  const channel = new Channel<AgentEventDto>(onEvent);
  try {
    return await invoke<AgentSteerOutcome>(
      Command.AgentSteer,
      mode && mode !== 'execute' ? { request, channel, mode } : { request, channel },
    );
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 读取计划记录及可选正文；M3 界面只用元数据和正文可用状态。 */
export function getAgentPlan(sessionId: string, planId: string): Promise<PlanDetailDto> {
  return call<PlanDetailDto>(Command.AgentGetPlan, { sessionId, planId });
}

/** 显式执行计划；命令在本轮结束后返回，事件经 Channel 推送。 */
export async function executeAgentPlan(
  request: AgentExecutePlanRequestDto,
  onEvent: (event: AgentEventDto) => void,
): Promise<void> {
  const channel = new Channel<AgentEventDto>(onEvent);
  try {
    await invoke(Command.AgentExecutePlan, { request, channel });
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 取消指定会话的指定轮次；启动尚未登记时由后端记下 */
export function cancelAgent(sessionId: string, turnId: number): Promise<void> {
  return call<void>(Command.AgentCancel, { sessionId, turnId });
}
