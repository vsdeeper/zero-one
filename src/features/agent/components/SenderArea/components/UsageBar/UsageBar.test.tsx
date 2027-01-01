import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@tests/render';
import UsageBar from './UsageBar';

const usage = {
  inputTokens: 100,
  contextWindow: 1000,
  occupancy: {
    system: 40,
    runtime: 20,
    conversation: 30,
    reasoning: 0,
    tool: 10,
    summary: 0,
    taskList: 0,
  },
  totals: {
    inputTokens: 100,
    outputTokens: 20,
    cacheHitTokens: 10,
    cacheMissTokens: 90,
  },
};

describe('UsageBar', () => {
  it('尚无用量时不展示', () => {
    renderWithProviders(<UsageBar />);
    expect(screen.queryByText(/缓存/)).not.toBeInTheDocument();
  });

  it('有分支时靠左展示当前分支', () => {
    renderWithProviders(<UsageBar branch="feature/harness-m5" />);
    const branchButton = screen.getByRole('button', { name: '当前分支 feature/harness-m5' });
    expect(branchButton).toHaveTextContent('feature/harness-m5');
    expect(branchButton.querySelector('.anticon-branches')).not.toBeNull();
    expect(screen.queryByText(/缓存/)).not.toBeInTheDocument();
  });

  it('用量条靠右展示累计 token 与缓存命中', () => {
    renderWithProviders(<UsageBar usage={usage} branch="main" />);
    expect(screen.getByRole('button', { name: '当前分支 main' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /缓存命中 10%/ })).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: '上下文已用 10%' })).toBeInTheDocument();
  });

  it('点开用量明细按左右列展示缓存命中与 tok 单位', async () => {
    const user = userEvent.setup();
    renderWithProviders(<UsageBar usage={usage} />);
    await user.click(screen.getByRole('button', { name: /缓存命中 10%/ }));
    expect(await screen.findByText('Token 用量')).toBeInTheDocument();
    expect(screen.getByText('120 tok')).toBeInTheDocument();
    expect(screen.getByText('未缓存输入')).toBeInTheDocument();
    expect(screen.getByText('90 tok')).toBeInTheDocument();
    expect(screen.getByText('缓存读取')).toBeInTheDocument();
    expect(screen.getByText('10 tok')).toBeInTheDocument();
    expect(screen.getByText('输出')).toBeInTheDocument();
    expect(screen.getByText('20 tok')).toBeInTheDocument();
  });

  it('点开上下文已用能分别看到系统提示词与运行上下文', async () => {
    const user = userEvent.setup();
    renderWithProviders(<UsageBar usage={usage} />);
    await user.click(screen.getByRole('progressbar', { name: '上下文已用 10%' }));
    expect(await screen.findByText('上下文已用 10%')).toBeInTheDocument();
    expect(screen.getByText('~100 tok / 1.0K')).toBeInTheDocument();
    expect(screen.getByText(/系统提示词/)).toBeInTheDocument();
    expect(screen.getByText('~40 tok')).toBeInTheDocument();
    expect(screen.getByText(/运行上下文/)).toBeInTheDocument();
    expect(screen.getByText('~20 tok')).toBeInTheDocument();
  });
});
