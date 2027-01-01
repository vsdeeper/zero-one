import { LeftOutlined, RightOutlined } from '@ant-design/icons';
import { Button, Card, Checkbox, Flex, Input, Radio, Typography } from 'antd';
import type { InputRef } from 'antd';
import { useEffect, useRef, useState } from 'react';
import type { QuestionDraft } from '../../types';
import type { QuestionCardProps } from './types';
import { optionLetter, stripOptionPrefix } from '../../utils';
import { allAnswered } from './utils';
import styles from './QuestionCard.module.css';

/** 输入框上方的提问卡：分页展示题目，保留草稿，全部作答后才能继续 */
export default function QuestionCard({
  questions,
  drafts,
  onDraftChange,
  onSubmit,
}: QuestionCardProps) {
  const [current, setCurrent] = useState(0);
  const [submitting, setSubmitting] = useState(false);
  const otherInputRef = useRef<InputRef>(null);
  const question = questions[current];
  const draft = drafts[current];

  useEffect(() => {
    if (!draft?.otherSelected) return;
    otherInputRef.current?.focus();
  }, [current, draft?.otherSelected]);

  if (!question || !draft) return null;

  const complete = allAnswered(questions, drafts);
  const last = current === questions.length - 1;
  const update = (patch: Partial<QuestionDraft>) => onDraftChange(current, patch);

  const chooseOption = (optionIndex: number) => {
    if (question.multiSelect) {
      const selected = draft.selected.includes(optionIndex)
        ? draft.selected.filter((item) => item !== optionIndex)
        : [...draft.selected, optionIndex];
      update({ selected, skipped: false });
      return;
    }
    update({
      selected: draft.selected[0] === optionIndex ? [] : [optionIndex],
      otherSelected: false,
      skipped: false,
    });
  };

  /** 点选或聚焦「其他」即视为选中；单选时清掉已点选项 */
  const selectOther = () => {
    if (question.multiSelect) {
      update({ otherSelected: !draft.otherSelected, skipped: false });
      return;
    }
    update({
      selected: [],
      otherSelected: !draft.otherSelected,
      skipped: false,
    });
  };

  const focusOther = () => {
    if (question.multiSelect) {
      update({ otherSelected: true, skipped: false });
      return;
    }
    update({ selected: [], otherSelected: true, skipped: false });
  };

  const skip = () => {
    update({ selected: [], otherSelected: false, otherText: '', skipped: true });
    if (!last) setCurrent((value) => value + 1);
  };

  const submit = async () => {
    if (!complete || submitting) return;
    setSubmitting(true);
    await onSubmit();
    setSubmitting(false);
  };

  return (
    <Flex vertical gap="small" className={styles.wrap}>
      <Card size="small" className={styles.card}>
        <Flex vertical gap="var(--app-margin-sm)">
          <Typography.Text type="secondary">问题</Typography.Text>
          <Typography.Text>{question.question}</Typography.Text>
          <Flex vertical gap="var(--app-margin-xs)">
            {question.options.map((option, index) => {
              const checked = draft.selected.includes(index);
              return (
                <Flex key={`${question.question}-${option.label}`} align="center" gap="small">
                  {question.multiSelect ? (
                    <Checkbox
                      className={styles.choice}
                      checked={checked}
                      onChange={() => chooseOption(index)}
                    >
                      {`${optionLetter(index)}. ${stripOptionPrefix(option.label)}${option.recommended ? '（推荐）' : ''}`}
                    </Checkbox>
                  ) : (
                    <Radio
                      className={styles.choice}
                      checked={checked}
                      onClick={() => chooseOption(index)}
                      onChange={() => undefined}
                    >
                      {`${optionLetter(index)}. ${stripOptionPrefix(option.label)}${option.recommended ? '（推荐）' : ''}`}
                    </Radio>
                  )}
                </Flex>
              );
            })}
            <Flex align="center" className={styles.otherRow}>
              {question.multiSelect ? (
                <Checkbox
                  className={styles.otherChoice}
                  checked={draft.otherSelected}
                  aria-label="其他"
                  onChange={selectOther}
                >
                  <Input
                    ref={otherInputRef}
                    className={`${styles.otherInput}${draft.otherSelected ? ` ${styles.otherInputActive}` : ''}`}
                    variant="borderless"
                    size="small"
                    value={draft.otherText}
                    placeholder="其他"
                    onClick={(event) => event.stopPropagation()}
                    onFocus={focusOther}
                    onChange={(event) => {
                      onDraftChange(current, {
                        otherText: event.target.value,
                        otherSelected: true,
                        skipped: false,
                      });
                    }}
                  />
                </Checkbox>
              ) : (
                <Radio
                  className={styles.otherChoice}
                  checked={draft.otherSelected}
                  aria-label="其他"
                  onClick={selectOther}
                  onChange={() => undefined}
                >
                  <Input
                    ref={otherInputRef}
                    className={`${styles.otherInput}${draft.otherSelected ? ` ${styles.otherInputActive}` : ''}`}
                    variant="borderless"
                    size="small"
                    value={draft.otherText}
                    placeholder="其他"
                    onClick={(event) => event.stopPropagation()}
                    onFocus={focusOther}
                    onChange={(event) => {
                      onDraftChange(current, {
                        otherText: event.target.value,
                        otherSelected: true,
                        skipped: false,
                        selected: [],
                      });
                    }}
                  />
                </Radio>
              )}
            </Flex>
          </Flex>
          <Flex align="center" justify="space-between" gap="small" style={{ width: '100%' }}>
            <Flex align="center" gap="var(--app-margin-xs)">
              {questions.length > 1 && (
                <>
                  <Button
                    type="text"
                    size="small"
                    shape="circle"
                    disabled={current === 0}
                    aria-label="上一题"
                    icon={<LeftOutlined />}
                    onClick={() => setCurrent((value) => Math.max(0, value - 1))}
                  />
                  <Typography.Text type="secondary">
                    {current + 1}/{questions.length}
                  </Typography.Text>
                  <Button
                    type="text"
                    size="small"
                    shape="circle"
                    disabled={last}
                    aria-label="下一题"
                    icon={<RightOutlined />}
                    onClick={() => setCurrent((value) => Math.min(questions.length - 1, value + 1))}
                  />
                </>
              )}
            </Flex>
            <Flex align="center" gap="var(--app-margin-xs)" className={styles.actions}>
              <Button type="text" size="small" aria-label="跳过" shape="round" onClick={skip}>
                跳过
              </Button>
              {last ? (
                <Button
                  size="small"
                  aria-label="继续"
                  type="primary"
                  shape="round"
                  loading={submitting}
                  disabled={!complete}
                  onClick={() => {
                    void submit();
                  }}
                >
                  继续
                </Button>
              ) : (
                <Button
                  size="small"
                  type="primary"
                  shape="round"
                  aria-label="下一步"
                  onClick={() => setCurrent((value) => Math.min(questions.length - 1, value + 1))}
                >
                  下一步
                </Button>
              )}
            </Flex>
          </Flex>
        </Flex>
      </Card>
    </Flex>
  );
}
