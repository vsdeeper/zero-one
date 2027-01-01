import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import PlanCards from './PlanCards';
import type { PlanCardsProps } from './types';

const pendingPlan = {
  id: 'p1',
  workspaceId: 'chat',
  title: '修复同步',
  summary: '按步骤处理',
  status: 'pending' as const,
  bodyAvailable: true,
  bodyPath: 'C:\\data\\plans\\p1.md',
  progress: null,
};

function renderCard(overrides: Partial<PlanCardsProps> = {}) {
  const onOpen = vi.fn();
  const onExecute = vi.fn();
  const onHide = vi.fn();
  render(
    <PlanCards
      plan={pendingPlan}
      runningMode="execute"
      running={false}
      onOpen={onOpen}
      onExecute={onExecute}
      onHide={onHide}
      {...overrides}
    />,
  );
  return { onOpen, onExecute, onHide };
}

describe('PlanCards', () => {
  it('展示计划内容，支持查看、执行和隐藏', async () => {
    const user = userEvent.setup();
    const { onOpen, onExecute, onHide } = renderCard();
    expect(screen.getByText('修复同步')).toBeInTheDocument();
    expect(screen.getByText('按步骤处理')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '查看' }));
    expect(onOpen).toHaveBeenCalledWith('p1');
    await user.click(screen.getByRole('button', { name: '执行' }));
    expect(onExecute).toHaveBeenCalledWith('p1');
    await user.click(screen.getByRole('button', { name: '隐藏计划' }));
    expect(onHide).toHaveBeenCalledTimes(1);
  });

  it('操作按钮靠右排列', () => {
    renderCard();
    const actions = screen.getByRole('button', { name: '查看' }).parentElement;
    expect(actions).toHaveClass('ant-flex');
    expect(actions?.parentElement).toHaveClass('ant-flex-justify-space-between');
  });

  it('不展示计划状态标签', () => {
    renderCard();
    expect(screen.queryByText('待执行')).not.toBeInTheDocument();
    expect(document.querySelector('.ant-tag')).toBeNull();
  });

  it('计划模式构建计划时按钮显示构建中', () => {
    renderCard({ runningMode: 'plan', running: true });
    const button = screen.getByRole('button', { name: /构建中/ });
    expect(button).toHaveClass('ant-btn-loading');
    expect(button).toBeDisabled();
  });

  it('执行模式的普通问答不把待执行计划标成构建中', () => {
    renderCard({ runningMode: 'execute', running: true });
    expect(screen.queryByRole('button', { name: /构建中/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '执行' })).toBeDisabled();
  });

  it('询问模式下运行不把计划按钮标成构建中', () => {
    renderCard({ runningMode: 'ask', running: true });
    expect(screen.queryByRole('button', { name: /构建中/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '执行' })).toBeDisabled();
  });

  it('计划实际执行时按钮显示构建中', () => {
    renderCard({
      plan: { ...pendingPlan, status: 'running' },
      executingPlanId: 'p1',
      running: true,
    });
    const button = screen.getByRole('button', { name: /构建中/ });
    expect(button).toHaveClass('ant-btn-loading');
    expect(button).toBeDisabled();
  });

  it('轮次结束后不因残留的执行状态持续显示构建中', () => {
    renderCard({
      plan: { ...pendingPlan, status: 'running' },
      executingPlanId: 'p1',
      running: false,
    });
    expect(screen.queryByRole('button', { name: /构建中/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '执行' })).toBeDisabled();
  });

  it('有待办时在操作行左侧展示进度', () => {
    renderCard({ plan: { ...pendingPlan, progress: { done: 3, total: 5 } } });
    const progress = screen.getByText('进度 3 / 5');
    const actions = screen.getByRole('button', { name: '查看' }).parentElement;
    expect(progress.parentElement?.parentElement).toBe(actions?.parentElement);
    expect(progress.parentElement?.parentElement).toHaveClass('ant-flex-justify-space-between');
  });

  it('没有进度信息时不展示进度', () => {
    renderCard();
    expect(screen.queryByText(/^进度/)).not.toBeInTheDocument();
  });

  it('正文缺失时提示且不能打开', () => {
    renderCard({ plan: { ...pendingPlan, bodyAvailable: false, bodyPath: null } });
    expect(screen.getByText('计划正文仅保存在创建它的设备上')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '查看' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '执行' })).toBeDisabled();
  });

  it('没有计划或计划已完成、已撤销时不显示', () => {
    const { rerender } = render(
      <PlanCards
        plan={undefined}
        runningMode="execute"
        running={false}
        onOpen={vi.fn()}
        onExecute={vi.fn()}
        onHide={vi.fn()}
      />,
    );
    expect(screen.queryByRole('button', { name: '隐藏计划' })).not.toBeInTheDocument();
    rerender(
      <PlanCards
        plan={{ ...pendingPlan, status: 'completed' }}
        runningMode="execute"
        running={false}
        onOpen={vi.fn()}
        onExecute={vi.fn()}
        onHide={vi.fn()}
      />,
    );
    expect(screen.queryByText('修复同步')).not.toBeInTheDocument();
    rerender(
      <PlanCards
        plan={{ ...pendingPlan, status: 'discarded' }}
        runningMode="execute"
        running={false}
        onOpen={vi.fn()}
        onExecute={vi.fn()}
        onHide={vi.fn()}
      />,
    );
    expect(screen.queryByText('修复同步')).not.toBeInTheDocument();
  });
});
