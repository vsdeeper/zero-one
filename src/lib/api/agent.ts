import { Channel, invoke } from '@tauri-apps/api/core';
import type { AgentEventDto } from './bindings/AgentEventDto';
import type { AgentExecutePlanRequestDto } from './bindings/AgentExecutePlanRequestDto';
import type { AgentModelParamsDto } from './bindings/AgentModelParamsDto';
import type { AgentStartRequestDto } from './bindings/AgentStartRequestDto';
import type { AgentSteerOutcome } from './bindings/AgentSteerOutcome';
import type { AgentSteerRequestDto } from './bindings/AgentSteerRequestDto';
import type { AgentSteerResultDto } from './bindings/AgentSteerResultDto';
import type { AgentTurnAcceptedDto } from './bindings/AgentTurnAcceptedDto';
import type { ApprovalDecision } from './bindings/ApprovalDecision';
import type { ApprovalDto } from './bindings/ApprovalDto';
import type { PlanDetailDto } from './bindings/PlanDetailDto';
import type { PlanDto } from './bindings/PlanDto';
import type { QuestionAnswerDto } from './bindings/QuestionAnswerDto';
import type { QuestionDto } from './bindings/QuestionDto';
import type { RunMode } from './bindings/RunMode';
import type { ToolResultMetaDto } from './bindings/ToolResultMetaDto';
import { call, Command, IpcError, toErrorMessage } from './ipc';

export type {
  AgentEventDto,
  AgentExecutePlanRequestDto,
  AgentModelParamsDto,
  AgentStartRequestDto,
  AgentSteerOutcome,
  AgentSteerRequestDto,
  AgentSteerResultDto,
  AgentTurnAcceptedDto,
  ApprovalDecision,
  ApprovalDto,
  PlanDetailDto,
  PlanDto,
  QuestionAnswerDto,
  QuestionDto,
  RunMode,
  ToolResultMetaDto,
};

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

/** 订阅会话事件流；重复订阅时后端替换旧 Channel */
export async function subscribeAgent(
  sessionId: string,
  onEvent: (event: AgentEventDto) => void,
): Promise<void> {
  const channel = new Channel<AgentEventDto>(onEvent);
  try {
    await invoke(Command.AgentSubscribe, { sessionId, channel });
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 启动一轮对话；准备成功后返回轮次，事件走会话订阅 */
export async function startAgent(request: AgentStartRequestDto): Promise<AgentTurnAcceptedDto> {
  try {
    return await invoke<AgentTurnAcceptedDto>(Command.AgentStart, { request });
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 执行中插话；本轮已结束时开始新的一轮 */
export async function steerAgent(request: AgentSteerRequestDto): Promise<AgentSteerResultDto> {
  try {
    return await invoke<AgentSteerResultDto>(Command.AgentSteer, { request });
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 读取计划记录及可选正文；M3 界面只用元数据和正文可用状态。 */
export function getAgentPlan(sessionId: string, planId: string): Promise<PlanDetailDto> {
  return call<PlanDetailDto>(Command.AgentGetPlan, { sessionId, planId });
}

/** 显式执行计划；受理后返回轮次，事件走会话订阅。 */
export async function executeAgentPlan(
  request: AgentExecutePlanRequestDto,
): Promise<AgentTurnAcceptedDto> {
  try {
    return await invoke<AgentTurnAcceptedDto>(Command.AgentExecutePlan, { request });
  } catch (error) {
    throw toIpcError(error);
  }
}

/** 对挂起的审批作出决定 */
export function approveAgent(
  sessionId: string,
  callId: string,
  decision: ApprovalDecision,
): Promise<void> {
  return call<void>(Command.AgentApprove, { sessionId, callId, decision });
}

/** 在提问卡上点继续提交逐题回答 */
export function answerAgent(
  sessionId: string,
  callId: string,
  answers: QuestionAnswerDto[],
): Promise<void> {
  return call<void>(Command.AgentAnswer, { sessionId, callId, answers });
}

/** 取消指定会话的指定轮次；本轮尚未登记或已经结束时由后端忽略 */
export function cancelAgent(sessionId: string, turnId: number): Promise<void> {
  return call<void>(Command.AgentCancel, { sessionId, turnId });
}
