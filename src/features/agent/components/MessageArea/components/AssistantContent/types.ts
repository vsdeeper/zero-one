import type { ChatPart } from '../../../../types';

export type AssistantContentProps = {
  parts: ChatPart[];
  streaming: boolean;
  startedAt: number;
  endedAt: number | null;
  limitReached?: boolean;
};
