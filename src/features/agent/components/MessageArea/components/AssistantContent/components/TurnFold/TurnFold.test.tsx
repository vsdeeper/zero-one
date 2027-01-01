import { act, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@tests/render';
import { describe, expect, it } from 'vitest';
import { AUTO_COLLAPSE_DELAY_MS } from '../../constants';
import TurnFold from './TurnFold';
import type { TurnFoldProps } from './types';

function renderFold(props: Partial<TurnFoldProps> & { answerStarted?: boolean } = {}) {
  return renderWithProviders(
    <TurnFold
      startedAt={0}
      endedAt={props.endedAt === undefined ? 2000 : props.endedAt}
      streaming={props.streaming ?? false}
      collapsible={props.collapsible ?? true}
      answerStarted={props.answerStarted ?? false}
      forceExpanded={props.forceExpanded}
    >
      {(expanded) => (
        <>
          {expanded ? <div>过程内容</div> : null}
          <div>答复正文</div>
        </>
      )}
    </TurnFold>,
  );
}

async function waitForAutoCollapse() {
  await act(async () => {
    await new Promise((resolve) => {
      window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
    });
  });
}

describe('TurnFold', () => {
  it('已有答复的历史消息默认收起过程，正文仍展示', () => {
    renderFold({ answerStarted: true });
    expect(screen.queryByText('过程内容')).not.toBeInTheDocument();
    expect(screen.getByText('答复正文')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '已完成 2秒' })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
  });

  it('开始输出答复后先保持展开再自动收起', async () => {
    const { rerender } = renderFold({
      endedAt: null,
      streaming: true,
      answerStarted: false,
    });
    expect(screen.getByText('过程内容')).toBeInTheDocument();

    rerender(
      <TurnFold startedAt={0} endedAt={null} streaming collapsible answerStarted>
        {(expanded) => (
          <>
            {expanded ? <div>过程内容</div> : null}
            <div>答复正文</div>
          </>
        )}
      </TurnFold>,
    );
    expect(screen.getByText('过程内容')).toBeInTheDocument();
    await waitForAutoCollapse();
    expect(screen.queryByText('过程内容')).not.toBeInTheDocument();
    expect(screen.getByText('答复正文')).toBeInTheDocument();
  });

  it('用户手动展开后，开始输出答复也不再自动收起', async () => {
    const user = userEvent.setup();
    const { rerender } = renderFold({
      endedAt: null,
      streaming: true,
      answerStarted: false,
    });
    const fold = screen.getByRole('button', { name: /工作中/ });
    await user.click(fold);
    expect(screen.queryByText('过程内容')).not.toBeInTheDocument();
    await user.click(fold);
    expect(screen.getByText('过程内容')).toBeInTheDocument();

    rerender(
      <TurnFold startedAt={0} endedAt={null} streaming collapsible answerStarted>
        {(expanded) => (
          <>
            {expanded ? <div>过程内容</div> : null}
            <div>答复正文</div>
          </>
        )}
      </TurnFold>,
    );
    await waitForAutoCollapse();
    expect(screen.getByText('过程内容')).toBeInTheDocument();
    expect(screen.getByText('答复正文')).toBeInTheDocument();
  });

  it('中断的历史轮次标题显示已中断', () => {
    renderWithProviders(
      <TurnFold startedAt={0} endedAt={0} streaming={false} interrupted collapsible>
        {(expanded) => (
          <>
            {expanded ? <div>过程内容</div> : null}
            <div>答复正文</div>
          </>
        )}
      </TurnFold>,
    );
    expect(screen.getByRole('button', { name: '已中断 0毫秒' })).toBeInTheDocument();
  });

  it('等待审批时即使已有答复也保持展开', () => {
    renderFold({ answerStarted: true, forceExpanded: true });
    expect(screen.getByText('过程内容')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '已完成 2秒' })).toHaveAttribute(
      'aria-expanded',
      'true',
    );
  });
});
