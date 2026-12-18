import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import HotkeyInput from './HotkeyInput';

describe('HotkeyInput', () => {
  it('展示时把 CommandOrControl 显示为 Ctrl', () => {
    render(<HotkeyInput value="CommandOrControl+Shift+C" onChange={vi.fn()} />);
    expect(screen.getByPlaceholderText('按下组合键')).toHaveValue('Ctrl+Shift+C');
  });

  it('聚焦后按下组合键，回调加速键字符串', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<HotkeyInput value="" onChange={onChange} />);

    await user.click(screen.getByPlaceholderText('按下组合键'));
    await user.keyboard('{Control>}{Shift>}c{/Shift}{/Control}');

    expect(onChange).toHaveBeenCalledWith('CommandOrControl+Shift+C');
  });

  it('只按单键或只按修饰键时不触发回调', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<HotkeyInput value="" onChange={onChange} />);

    await user.click(screen.getByPlaceholderText('按下组合键'));
    await user.keyboard('c');
    await user.keyboard('{Control}');

    expect(onChange).not.toHaveBeenCalled();
  });

  it('键盘事件默认行为被拦截，避免 Tab 等键移走焦点', () => {
    render(<HotkeyInput value="" onChange={vi.fn()} />);
    const input = screen.getByPlaceholderText('按下组合键');

    // fireEvent 返回 false 表示事件被 preventDefault
    const notPrevented = fireEvent.keyDown(input, { key: 'Tab', code: 'Tab', ctrlKey: true });

    expect(notPrevented).toBe(false);
  });

  it('禁用时无法聚焦录制', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<HotkeyInput value="" disabled onChange={onChange} />);
    const input = screen.getByPlaceholderText('按下组合键');

    expect(input).toBeDisabled();
    await user.click(input);
    await user.keyboard('{Control>}c{/Control}');

    expect(input).not.toHaveFocus();
    expect(onChange).not.toHaveBeenCalled();
  });
});
