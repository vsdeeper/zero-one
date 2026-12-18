/** 将浏览器 KeyboardEvent 转为 global-shortcut 加速键字符串 */
export function eventToAccelerator(event: KeyboardEvent): string | null {
  const key = normalizeKey(event);
  if (!key) return null;

  const parts: string[] = [];
  if (event.ctrlKey || event.metaKey) parts.push('CommandOrControl');
  if (event.altKey) parts.push('Alt');
  if (event.shiftKey) parts.push('Shift');

  // 至少要有一个修饰键，避免抢占单键
  if (parts.length === 0) return null;

  parts.push(key);
  return parts.join('+');
}

/** 展示用：Windows 上把 CommandOrControl 显示为 Ctrl */
export function formatAcceleratorForDisplay(accelerator: string): string {
  return accelerator.replaceAll('CommandOrControl', 'Ctrl').replaceAll('Command', 'Ctrl');
}

function normalizeKey(event: KeyboardEvent): string | null {
  const { key, code } = event;
  if (key === 'Control' || key === 'Meta' || key === 'Alt' || key === 'Shift') {
    return null;
  }

  if (/^Key[A-Z]$/.test(code)) {
    return code.slice(3);
  }
  if (/^Digit[0-9]$/.test(code)) {
    return code.slice(5);
  }
  if (/^F([1-9]|1[0-2])$/.test(code)) {
    return code;
  }

  const special: Record<string, string> = {
    Space: 'Space',
    ArrowUp: 'Up',
    ArrowDown: 'Down',
    ArrowLeft: 'Left',
    ArrowRight: 'Right',
    Escape: 'Esc',
    Enter: 'Enter',
    Tab: 'Tab',
    Backspace: 'Backspace',
    Delete: 'Delete',
    Insert: 'Insert',
    Home: 'Home',
    End: 'End',
    PageUp: 'PageUp',
    PageDown: 'PageDown',
  };
  if (special[code]) return special[code];

  if (key.length === 1) {
    return key.toUpperCase();
  }
  return null;
}
