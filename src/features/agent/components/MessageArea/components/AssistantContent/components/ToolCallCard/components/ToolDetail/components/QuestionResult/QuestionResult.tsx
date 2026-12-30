import { Flex, Typography } from 'antd';
import type { QuestionResultProps } from './types';
import { formatAnswer } from './utils';
import styles from './QuestionResult.module.css';

/** 提问工具卡片：弱化展示题目与作答；改用消息回复时注明未作答 */
export default function QuestionResult({ part }: QuestionResultProps) {
  if (!part.questions?.length) return null;
  const loading = part.toolStatus === 'loading' && !part.questionEndedByMessage;
  return (
    <Flex vertical gap="var(--app-margin-xxs)" className={styles.list}>
      {part.questions.map((question, index) => {
        const answer = part.questionAnswers?.find((item) => item.questionIndex === index);
        const text =
          !answer && loading
            ? '等待回答…'
            : formatAnswer(question, answer, Boolean(part.questionEndedByMessage));
        const title =
          part.questions && part.questions.length > 1
            ? `${index + 1}. ${question.question}`
            : question.question;
        return (
          <Typography.Text key={`${question.question}-${index}`} type="secondary">
            {title}
            {text}
          </Typography.Text>
        );
      })}
    </Flex>
  );
}
