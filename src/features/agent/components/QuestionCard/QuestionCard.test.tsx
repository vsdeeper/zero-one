import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { QuestionDto } from '@/lib/api';
import type { QuestionDraft } from '../../types';
import QuestionCard from './QuestionCard';

const questions: QuestionDto[] = [
  {
    question: '选哪个',
    options: [
      { label: '甲', recommended: true },
      { label: '乙', recommended: false },
    ],
    multiSelect: false,
  },
  {
    question: '哪些',
    options: [
      { label: '一', recommended: false },
      { label: '二', recommended: false },
    ],
    multiSelect: true,
  },
];

function Harness({ onSubmit }: { onSubmit: () => Promise<boolean> }) {
  const [drafts, setDrafts] = useState<QuestionDraft[]>(
    questions.map(() => ({
      selected: [],
      otherSelected: false,
      otherText: '',
      skipped: false,
    })),
  );
  return (
    <QuestionCard
      questions={questions}
      drafts={drafts}
      onDraftChange={(index, patch) =>
        setDrafts((current) =>
          current.map((draft, currentIndex) =>
            currentIndex === index ? { ...draft, ...patch } : draft,
          ),
        )
      }
      onSubmit={onSubmit}
    />
  );
}

describe('QuestionCard', () => {
  it('推荐选项排在第一且不预选，跳过第一题后继续按钮仍禁用', async () => {
    const user = userEvent.setup();
    render(<Harness onSubmit={vi.fn(async () => true)} />);
    const recommended = screen.getByRole('radio', { name: 'A. 甲（推荐）' });
    expect(recommended).not.toBeChecked();
    expect(screen.queryByRole('button', { name: '继续' })).not.toBeInTheDocument();
    expect(screen.queryByText('0 / 2')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '上一题' })).toHaveClass('ant-btn-circle');
    expect(screen.getByRole('button', { name: '下一题' })).toHaveClass('ant-btn-circle');
    expect(screen.getByRole('button', { name: '下一步' })).toHaveClass('ant-btn-primary');
    await user.click(screen.getByRole('button', { name: '跳过' }));
    expect(screen.getByText('2/2')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '继续' })).toBeDisabled();
  });

  it('只有一题时不显示切题按钮', () => {
    render(
      <QuestionCard
        questions={[questions[0]]}
        drafts={[
          {
            selected: [],
            otherSelected: false,
            otherText: '',
            skipped: false,
          },
        ]}
        onDraftChange={vi.fn()}
        onSubmit={vi.fn(async () => true)}
      />,
    );
    expect(screen.queryByRole('button', { name: '上一题' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '下一题' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '继续' })).toBeInTheDocument();
  });

  it('全部作答后点继续提交，最后一题跳过仍停留在当前页', async () => {
    const user = userEvent.setup();
    const onSubmit = vi.fn(async () => true);
    render(<Harness onSubmit={onSubmit} />);
    await user.click(screen.getByRole('radio', { name: 'A. 甲（推荐）' }));
    await user.click(screen.getByRole('button', { name: '下一步' }));
    expect(screen.getByText('2/2')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '跳过' }));
    expect(screen.getByText('2/2')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '继续' })).toBeEnabled();
    await user.click(screen.getByRole('button', { name: '继续' }));
    expect(onSubmit).toHaveBeenCalledTimes(1);
  });

  it('其他保留单选，聚焦输入即选中，未填写不算作答', async () => {
    const user = userEvent.setup();
    render(<Harness onSubmit={vi.fn(async () => true)} />);
    expect(screen.queryByRole('button', { name: '收起提问' })).not.toBeInTheDocument();
    expect(screen.getByRole('radio', { name: '其他' })).toBeInTheDocument();
    expect(screen.getByPlaceholderText('其他').className).not.toMatch(/otherInputActive/);
    expect(screen.getByRole('button', { name: '跳过' })).toHaveClass('ant-btn-text');
    await user.click(screen.getByPlaceholderText('其他'));
    expect(screen.getByPlaceholderText('其他').className).toMatch(/otherInputActive/);
    await user.click(screen.getByRole('button', { name: '下一步' }));
    await user.click(screen.getByRole('button', { name: '跳过' }));
    expect(screen.getByRole('button', { name: '继续' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '上一题' }));
    await user.type(screen.getByPlaceholderText('其他'), '补充');
    await user.click(screen.getByRole('button', { name: '下一步' }));
    expect(screen.getByRole('button', { name: '继续' })).toBeEnabled();
  });

  it('勾选其他前的单选或多选后输入框自动聚焦', async () => {
    const user = userEvent.setup();
    render(<Harness onSubmit={vi.fn(async () => true)} />);
    await user.click(screen.getByRole('radio', { name: '其他' }));
    await waitFor(() => expect(screen.getByPlaceholderText('其他')).toHaveFocus());
    await user.click(screen.getByRole('button', { name: '下一步' }));
    await user.click(screen.getByRole('checkbox', { name: '其他' }));
    await waitFor(() => expect(screen.getByPlaceholderText('其他')).toHaveFocus());
  });

  it('选项文案去掉模型自带的序号前缀', () => {
    render(
      <QuestionCard
        questions={[
          {
            question: '先做哪个功能？',
            options: [
              { label: 'A: 简历模板', recommended: false },
              { label: 'B: 简历样本', recommended: false },
            ],
            multiSelect: false,
          },
        ]}
        drafts={[
          {
            selected: [],
            otherSelected: false,
            otherText: '',
            skipped: false,
          },
        ]}
        onDraftChange={vi.fn()}
        onSubmit={vi.fn(async () => true)}
      />,
    );
    expect(screen.getByRole('radio', { name: 'A. 简历模板' })).toBeInTheDocument();
    expect(screen.queryByRole('radio', { name: 'A. A: 简历模板' })).not.toBeInTheDocument();
  });
});
