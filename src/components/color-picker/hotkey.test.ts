import { describe, expect, it } from 'vitest';
import { eventToAccelerator, formatAcceleratorForDisplay } from './hotkey';

function keyEvent(
  partial: Partial<KeyboardEvent> & Pick<KeyboardEvent, 'key' | 'code'>,
): KeyboardEvent {
  return {
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    shiftKey: false,
    ...partial,
  } as KeyboardEvent;
}

describe('hotkey helpers', () => {
  it('录制 Ctrl+Shift+C 为 CommandOrControl+Shift+C', () => {
    const accelerator = eventToAccelerator(
      keyEvent({ key: 'c', code: 'KeyC', ctrlKey: true, shiftKey: true }),
    );
    expect(accelerator).toBe('CommandOrControl+Shift+C');
  });

  it('无修饰键时拒绝单键', () => {
    expect(eventToAccelerator(keyEvent({ key: 'c', code: 'KeyC' }))).toBeNull();
  });

  it('展示时把 CommandOrControl 显示为 Ctrl', () => {
    expect(formatAcceleratorForDisplay('CommandOrControl+Shift+C')).toBe('Ctrl+Shift+C');
  });

  it('展示时把单独的 Command 也显示为 Ctrl，其余原样保留', () => {
    expect(formatAcceleratorForDisplay('Command+Alt+Space')).toBe('Ctrl+Alt+Space');
    expect(formatAcceleratorForDisplay('Alt+F5')).toBe('Alt+F5');
  });

  it('Meta 键与 Ctrl 等价，Alt 在 Ctrl 之后、Shift 之前', () => {
    expect(eventToAccelerator(keyEvent({ key: 'k', code: 'KeyK', metaKey: true }))).toBe(
      'CommandOrControl+K',
    );
    expect(
      eventToAccelerator(
        keyEvent({ key: 'k', code: 'KeyK', ctrlKey: true, altKey: true, shiftKey: true }),
      ),
    ).toBe('CommandOrControl+Alt+Shift+K');
  });

  it.each(['Control', 'Meta', 'Alt', 'Shift'])('只按下修饰键 %s 时不生成加速键', (key) => {
    expect(
      eventToAccelerator(keyEvent({ key, code: `${key}Left`, ctrlKey: true, altKey: true })),
    ).toBeNull();
  });

  it('数字键与 F1-F12 按物理键码录制', () => {
    expect(eventToAccelerator(keyEvent({ key: '!', code: 'Digit1', ctrlKey: true }))).toBe(
      'CommandOrControl+1',
    );
    expect(eventToAccelerator(keyEvent({ key: 'F12', code: 'F12', altKey: true }))).toBe('Alt+F12');
  });

  it('超出 F1-F12 的功能键不受支持', () => {
    expect(eventToAccelerator(keyEvent({ key: 'F13', code: 'F13', ctrlKey: true }))).toBeNull();
  });

  it.each([
    ['Space', ' ', 'Space'],
    ['ArrowUp', 'ArrowUp', 'Up'],
    ['ArrowDown', 'ArrowDown', 'Down'],
    ['ArrowLeft', 'ArrowLeft', 'Left'],
    ['ArrowRight', 'ArrowRight', 'Right'],
    ['Escape', 'Escape', 'Esc'],
    ['Enter', 'Enter', 'Enter'],
    ['Tab', 'Tab', 'Tab'],
    ['Backspace', 'Backspace', 'Backspace'],
    ['Delete', 'Delete', 'Delete'],
    ['Insert', 'Insert', 'Insert'],
    ['Home', 'Home', 'Home'],
    ['End', 'End', 'End'],
    ['PageUp', 'PageUp', 'PageUp'],
    ['PageDown', 'PageDown', 'PageDown'],
  ])('特殊键 %s 映射为 %s 对应的加速键名', (code, key, expected) => {
    expect(eventToAccelerator(keyEvent({ key, code, ctrlKey: true }))).toBe(
      `CommandOrControl+${expected}`,
    );
  });

  it('其余单字符按键转大写，多字符未知按键返回 null', () => {
    expect(eventToAccelerator(keyEvent({ key: '-', code: 'Minus', ctrlKey: true }))).toBe(
      'CommandOrControl+-',
    );
    expect(eventToAccelerator(keyEvent({ key: 'Dead', code: 'Quote', ctrlKey: true }))).toBeNull();
  });
});
