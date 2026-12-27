import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import SenderArea from './SenderArea';
import styles from './SenderArea.module.css';
import type { SenderAreaProps } from './types';

function props(overrides: Partial<SenderAreaProps> = {}): SenderAreaProps {
  return {
    running: false,
    mode: 'execute',
    inputDisabled: false,
    unavailable: false,
    hasModels: true,
    cascaderOptions: [],
    cascaderValue: undefined,
    onCascaderChange: vi.fn(),
    onModeChange: vi.fn(),
    onSend: vi.fn(async () => true),
    onCancel: vi.fn(async () => undefined),
    ...overrides,
  };
}

describe('SenderArea 运行模式', () => {
  it('菜单只提供计划和询问，展示图标、名称和描述，选中后显示可移除标签', async () => {
    const user = userEvent.setup();
    const value = props();
    const first = render(<SenderArea {...value} />);
    await user.click(screen.getByRole('button', { name: '更多操作' }));
    expect(await screen.findByText('生成实现计划')).toBeInTheDocument();
    const items = document.querySelectorAll('.ant-dropdown-menu-item');
    expect(items).toHaveLength(2);
    expect(items[0]).toHaveTextContent('计划生成实现计划');
    expect(items[0].querySelector(`.anticon-unordered-list.${styles.planModeIcon}`)).not.toBeNull();
    expect(items[1]).toHaveTextContent('询问回答问题，不进行编辑');
    expect(items[1].querySelector(`.anticon-question-circle.${styles.askModeIcon}`)).not.toBeNull();
    expect(screen.queryByText('执行')).not.toBeInTheDocument();
    await user.click(screen.getByText('计划'));
    expect(value.onModeChange).toHaveBeenCalledWith('plan');

    first.unmount();
    render(<SenderArea {...value} mode="plan" />);
    expect(document.querySelector('.ant-tag')).toHaveTextContent('计划');
    await user.click(screen.getByRole('button', { name: /close/i }));
    expect(value.onModeChange).toHaveBeenLastCalledWith('execute');
  });
});
