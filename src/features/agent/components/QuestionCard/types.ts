import type { QuestionDto } from '@/lib/api';
import type { QuestionDraft } from '../../types';

export type QuestionCardProps = {
  questions: QuestionDto[];
  drafts: QuestionDraft[];
  onDraftChange: (index: number, patch: Partial<QuestionDraft>) => void;
  onSubmit: () => Promise<boolean>;
};
