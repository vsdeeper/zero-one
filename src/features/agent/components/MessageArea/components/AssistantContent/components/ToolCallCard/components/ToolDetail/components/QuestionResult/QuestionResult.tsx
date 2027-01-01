import { Flex, Typography } from 'antd';
import { isQuestionWaiting } from '../../../../utils';
import type { QuestionResultProps } from './types';
import { formatAnswer } from './utils';
import styles from './QuestionResult.module.css';

/** 提问结束后弱化展示题目与作答；等待时题目在提问卡上，改用消息回复时注明未作答 */
export default function QuestionResult({ part }: QuestionResultProps) {
  if (!part.questions?.length || isQuestionWaiting(part)) return null;
  return (
    <Flex vertical className={styles.list}>
      {part.questions.map((question, index) => {
        const answer = part.questionAnswers?.find((item) => item.questionIndex === index);
        const text = formatAnswer(question, answer, Boolean(part.questionEndedByMessage));
        const title =
          part.questions && part.questions.length > 1
            ? `${index + 1}. ${question.question}`
            : question.question;
        return (
          <Flex vertical key={`${question.question}-${index}`}>
            <Typography.Text type="secondary">{title}</Typography.Text>
            <Typography.Text type="secondary">{text}</Typography.Text>
          </Flex>
        );
      })}
    </Flex>
  );
}
