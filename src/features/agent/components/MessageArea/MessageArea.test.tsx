import { fireEvent, waitFor } from '@testing-library/react';
import { renderWithProviders } from '@tests/render';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import MessageArea from './MessageArea';
import styles from './MessageArea.module.css';
import type { ChatMessage } from '../../types';

const messages: ChatMessage[] = [
  { id: 'u1', role: 'user', content: '你好', streaming: false },
  {
    id: 'a1',
    role: 'assistant',
    streaming: false,
    startedAt: 1000,
    endedAt: 2000,
    parts: [{ id: 't1', kind: 'text', text: '你好', startedAt: 1000, endedAt: 2000 }],
  },
];

/** 固定滚动度量，便于断言贴底和加载后还原位置 */
function mockScrollMetrics(
  scrollHeight: { current: number },
  scrollTop: (value: number) => void,
  scrollTopValue: { current: number } = { current: 0 },
) {
  Object.defineProperty(HTMLElement.prototype, 'scrollHeight', {
    configurable: true,
    get() {
      const bubbles = document.querySelectorAll('.ant-bubble').length;
      if (bubbles > 2) return 1200;
      return scrollHeight.current;
    },
  });
  Object.defineProperty(HTMLElement.prototype, 'clientHeight', {
    configurable: true,
    get() {
      return 200;
    },
  });
  Object.defineProperty(HTMLElement.prototype, 'scrollTop', {
    configurable: true,
    get() {
      return scrollTopValue.current;
    },
    set(value: number) {
      scrollTopValue.current = value;
      scrollTop(value);
    },
  });
}

const olderMessages: ChatMessage[] = [
  { id: 'u0', role: 'user', content: '更早', streaming: false },
  ...messages,
];

/** 加载完成后才插入更早消息，模拟真实的先取数再提交 */
function LoadMoreHarness({ onLoadMore }: { onLoadMore: () => Promise<void> }) {
  const [current, setCurrent] = useState(messages);
  return (
    <MessageArea
      messages={current}
      onApprove={async () => undefined}
      hasMore
      onLoadMore={async () => {
        await onLoadMore();
        setCurrent(olderMessages);
      }}
      resetKey="chat"
    />
  );
}

describe('MessageArea', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('打开已有消息时默认滚到底部', () => {
    const scrollTop = vi.fn();
    mockScrollMetrics({ current: 800 }, scrollTop);

    renderWithProviders(
      <MessageArea messages={messages} onApprove={async () => undefined} resetKey="chat" />,
    );

    expect(scrollTop).toHaveBeenCalledWith(800);
  });

  it('Bubble.List 不再作为内部滚动层', () => {
    const { container } = renderWithProviders(
      <MessageArea messages={messages} onApprove={async () => undefined} resetKey="chat" />,
    );

    const list = container.querySelector('.ant-bubble-list');
    const scrollBox = container.querySelector('.ant-bubble-list-scroll-box');
    expect(list?.getAttribute('style')).toContain('max-height: none');
    expect(scrollBox?.getAttribute('style')).toContain('max-height: none');
    expect(scrollBox?.getAttribute('style')).toContain('overflow: visible');
    expect(scrollBox).not.toHaveClass('ant-bubble-list-autoscroll');
  });

  it('外层滚近顶部时加载更早历史并还原位置', async () => {
    const scrollTop = vi.fn();
    const scrollHeight = { current: 800 };
    const scrollTopValue = { current: 20 };
    mockScrollMetrics(scrollHeight, scrollTop, scrollTopValue);
    const onLoadMore = vi.fn(async () => undefined);

    const { container } = renderWithProviders(<LoadMoreHarness onLoadMore={onLoadMore} />);

    const box = container.querySelector(`.${styles.messageArea}`) as HTMLElement;
    scrollTopValue.current = 20;
    fireEvent.scroll(box);

    await waitFor(() => expect(onLoadMore).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(scrollTop).toHaveBeenCalledWith(420));
  });
});
