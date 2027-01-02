import { Channel, invoke } from '@tauri-apps/api/core';
import type { AgentEventDto } from './bindings/AgentEventDto';
import type { AgentItemDto } from './bindings/AgentItemDto';
import type { AgentItemPageDto } from './bindings/AgentItemPageDto';
import type { OccupancyDto } from './bindings/OccupancyDto';
import type { AgentSessionDto } from './bindings/AgentSessionDto';
import type { AgentUpdateSessionDto } from './bindings/AgentUpdateSessionDto';
import type { AgentUsageDto } from './bindings/AgentUsageDto';
import type { AgentExecutePlanRequestDto } from './bindings/AgentExecutePlanRequestDto';
import type { AgentModelParamsDto } from './bindings/AgentModelParamsDto';
import type { AgentStartRequestDto } from './bindings/AgentStartRequestDto';
import type { AgentSteerOutcome } from './bindings/AgentSteerOutcome';
import type { AgentSteerRequestDto } from './bindings/AgentSteerRequestDto';
import type { AgentSteerResultDto } from './bindings/AgentSteerResultDto';
import type { AgentTurnAcceptedDto } from './bindings/AgentTurnAcceptedDto';
import type { ApprovalDecision } from './bindings/ApprovalDecision';
import type { ApprovalDto } from './bindings/ApprovalDto';
import type { ApprovalStatusDto } from './bindings/ApprovalStatusDto';
import type { PlanDetailDto } from './bindings/PlanDetailDto';
import type { PlanDto } from './bindings/PlanDto';
import type { QuestionAnswerDto } from './bindings/QuestionAnswerDto';
import type { QuestionDto } from './bindings/QuestionDto';
import type { RunMode } from './bindings/RunMode';
import type { ToolResultMetaDto } from './bindings/ToolResultMetaDto';
import { call, Command, IpcError, toErrorMessage } from './ipc';

export type {
  AgentEventDto,
  AgentItemDto,
  AgentItemPageDto,
  AgentSessionDto,
  OccupancyDto,
  AgentUpdateSessionDto,
  AgentUsageDto,
  AgentExecutePlanRequestDto,
  AgentModelParamsDto,
  AgentStartRequestDto,
  AgentSteerOutcome,
  AgentSteerRequestDto,
  AgentSteerResultDto,
  AgentTurnAcceptedDto,
  ApprovalDecision,
  ApprovalDto,
  ApprovalStatusDto,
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

/** 按会话留住 Channel，切走工作区后后台循环仍能把事件送到前端 */
const sessionChannels = new Map<string, Channel<AgentEventDto>>();

/** 订阅会话事件流；重复订阅时后端只替换接收端，并补发尚未写入历史的事件 */
export async function subscribeAgent(
  sessionId: string,
  onEvent: (event: AgentEventDto) => void,
): Promise<number> {
  const channel = new Channel<AgentEventDto>(onEvent);
  sessionChannels.set(sessionId, channel);
  try {
    return await invoke<number>(Command.AgentSubscribe, { sessionId, channel });
  } catch (error) {
    if (sessionChannels.get(sessionId) === channel) {
      sessionChannels.delete(sessionId);
    }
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

/** 打开工作区并取得会话；不传 id 时按库中记录的当前工作区恢复 */
export function openAgentWorkspace(workspaceId?: string): Promise<AgentSessionDto> {
  return call<AgentSessionDto>(Command.AgentOpenWorkspace, {
    workspaceId: workspaceId ?? null,
  });
}

/** 读取该工作区会话的当前状态；不改当前工作区，也不记打开时间 */
export function getAgentSession(workspaceId: string): Promise<AgentSessionDto> {
  return call<AgentSessionDto>(Command.AgentGetSession, { workspaceId });
}

/** 按轮分页加载历史；beforeSeq 为空时取最近一页 */
export function listAgentItems(
  sessionId: string,
  beforeSeq?: number | null,
): Promise<AgentItemPageDto> {
  return call<AgentItemPageDto>(Command.AgentListItems, {
    sessionId,
    beforeSeq: beforeSeq ?? null,
  });
}

/** 保存会话的模型、模式与推理 */
export function updateAgentSession(request: AgentUpdateSessionDto): Promise<AgentSessionDto> {
  return call<AgentSessionDto>(Command.AgentUpdateSession, { request });
}

/** 读取内存会话作废世代号；拉取换库并丢掉内存会话后递增 */
export function getAgentStoreGeneration(): Promise<number> {
  return call<number>(Command.AgentStoreGeneration);
}

/** 读取占用与本会话累计用量 */
export function getAgentUsage(
  sessionId: string,
  contextWindow?: number | null,
): Promise<AgentUsageDto> {
  return call<AgentUsageDto>(Command.AgentGetUsage, {
    sessionId,
    contextWindow: contextWindow ?? null,
  });
}
