import type { QuestionDto } from '@/lib/api';
import type { QuestionDraft } from '../../types';

/** 跳过、选中任一选项或填写了「其他」都算作答；只选「其他」未填写不算 */
export function isQuestionAnswered(
  question: QuestionDto,
  draft: QuestionDraft | undefined,
): boolean {
  if (!draft) return false;
  if (draft.skipped) return true;
  if (draft.otherSelected && draft.otherText.trim().length > 0) return true;
  return draft.selected.some((index) => index >= 0 && index < question.options.length);
}

export function answeredCount(questions: QuestionDto[], drafts: QuestionDraft[]): number {
  return questions.filter((question, index) => isQuestionAnswered(question, drafts[index])).length;
}

export function allAnswered(questions: QuestionDto[], drafts: QuestionDraft[]): boolean {
  return questions.every((question, index) => isQuestionAnswered(question, drafts[index]));
}
