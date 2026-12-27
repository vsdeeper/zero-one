import type { PlanDto, RunMode } from '@/lib/api';

export type PlanCardsProps = {
  plan?: PlanDto;
  runningMode?: RunMode;
  executingPlanId?: string;
  running: boolean;
  onOpen: (planId: string) => void;
  onExecute: (planId: string) => void;
  onHide: () => void;
};
