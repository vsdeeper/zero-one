import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@tests/render';
import UsageBar from './UsageBar';

describe('UsageBar', () => {
  it('尚无用量时不展示', () => {
    renderWithProviders(<UsageBar />);
    expect(screen.queryByText(/缓存/)).not.toBeInTheDocument();
  });

  it('点开占用明细能分别看到系统提示词与运行上下文', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <UsageBar
        usage={{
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
        }}
      />,
    );
    expect(screen.getByText(/缓存 10%/)).toBeInTheDocument();
    await user.click(screen.getByText('10%'));
    expect(await screen.findByText(/系统提示词/)).toBeInTheDocument();
    expect(screen.getByText(/运行上下文/)).toBeInTheDocument();
  });
});
