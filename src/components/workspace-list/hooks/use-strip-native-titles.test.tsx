import { render, waitFor } from '@testing-library/react';
import { useRef } from 'react';
import { describe, expect, it } from 'vitest';
import { useStripNativeTitles } from './use-strip-native-titles';

function Harness() {
  const rootRef = useRef<HTMLDivElement>(null);
  useStripNativeTitles(rootRef);
  return (
    <div ref={rootRef}>
      <span title="聊天">聊天</span>
    </div>
  );
}

describe('useStripNativeTitles', () => {
  it('挂载后清掉范围内的原生 title，并拦住后续写入', async () => {
    const { container } = render(<Harness />);
    const item = container.querySelector('span');
    expect(item).not.toBeNull();
    await waitFor(() => expect(item).not.toHaveAttribute('title'));

    item?.setAttribute('title', '聊天');
    await waitFor(() => expect(item).not.toHaveAttribute('title'));
  });
});
