import type { QuestionAnswerDto, QuestionDto } from '@/lib/api';
import { optionLetter, stripOptionPrefix } from '../../../../../../../../../../utils';

/** 把一道题的作答整理成卡片上的中文摘要 */
export function formatAnswer(
  question: QuestionDto,
  answer: QuestionAnswerDto | undefined,
  endedByMessage: boolean,
): string {
  if (answer?.skipped) return '已跳过';
  if (answer) {
    const parts = answer.selected
      .map((index) => question.options[index])
      .filter((option): option is NonNullable<typeof option> => Boolean(option))
      .map((option) => {
        const index = question.options.indexOf(option);
        return `${optionLetter(index)}. ${stripOptionPrefix(option.label)}`;
      });
    if (answer.other) parts.push(`其他：${answer.other}`);
    return parts.length > 0 ? parts.join('；') : '未作答';
  }
  return endedByMessage ? '未作答（已改用消息回复）' : '未作答';
}
