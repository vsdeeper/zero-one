import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import PlanTabs from './PlanTabs';

describe('PlanTabs', () => {
  it('没有计划内容时整栏隐藏', () => {
    const { container } = render(<PlanTabs hasPlan={false} visible={false} onToggle={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
    expect(screen.queryByRole('button', { name: '计划' })).not.toBeInTheDocument();
  });

  it('点击计划按钮切换显隐状态', async () => {
    const user = userEvent.setup();
    const onToggle = vi.fn();
    const { rerender } = render(<PlanTabs hasPlan visible={true} onToggle={onToggle} />);
    const button = screen.getByRole('button', { name: '计划' });
    expect(button).toHaveAttribute('aria-pressed', 'true');
    expect(button).not.toHaveAttribute('title');
    await user.click(button);
    expect(onToggle).toHaveBeenCalledTimes(1);

    rerender(<PlanTabs hasPlan visible={false} onToggle={onToggle} />);
    const hiddenButton = screen.getByRole('button', { name: '计划' });
    expect(hiddenButton).toHaveAttribute('aria-pressed', 'false');
    expect(hiddenButton).not.toHaveAttribute('title');
  });
});
