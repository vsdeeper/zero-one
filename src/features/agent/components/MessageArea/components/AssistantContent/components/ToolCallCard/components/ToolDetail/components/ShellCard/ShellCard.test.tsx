import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@tests/render';
import { describe, expect, it, vi } from 'vitest';
import type { ChatPart } from '../../../../../../../../../../types';
import ShellCard from './ShellCard';
import { shellCommand } from './utils';

const base: ChatPart = {
  id: 'part-1',
  kind: 'tool',
  text: '',
  startedAt: 1,
  endedAt: null,
  callId: 'c1',
  name: 'run_shell',
  workspaceRoot: 'C:\\work',
  toolStatus: 'loading',
  approval: {
    kind: 'shell',
    command: 'bash tools/check.sh',
    timeoutSeconds: 120,
    scripts: [{ path: 'tools/check.sh', content: 'echo hi', truncated: false }],
    risks: ['命令或附带脚本可能访问受保护的凭据位置'],
  },
  approvalStatus: 'pending',
};

describe('ShellCard', () => {
  it('展示完整命令、脚本和风险提示，按钮统一为允许与拒绝', async () => {
    const user = userEvent.setup();
    const onApprove = vi.fn(async () => undefined);
    const { container } = renderWithProviders(<ShellCard part={base} onApprove={onApprove} />);
    expect(screen.getByText('bash tools/check.sh')).toBeInTheDocument();
    expect(screen.getByText('tools/check.sh')).toBeInTheDocument();
    await waitFor(() => {
      expect(container.querySelector('diffs-container')?.shadowRoot?.textContent).toContain(
        'echo hi',
      );
    });
    expect(screen.getByText('命令或附带脚本可能访问受保护的凭据位置')).toBeInTheDocument();
    expect(container.querySelector('.ant-divider-dashed')).not.toBeNull();
    const title = screen.getByText('审批').closest<HTMLElement>('.ant-card-head-title');
    expect(title?.style.fontWeight).toBe('normal');
    expect(screen.queryByText('命令')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '允许' }).closest('.ant-card-extra')).not.toBeNull();
    await user.click(screen.getByRole('button', { name: '允许' }));
    expect(onApprove).toHaveBeenCalledWith('c1', 'allow');
    await user.click(screen.getByRole('button', { name: '拒绝' }));
    expect(onApprove).toHaveBeenCalledWith('c1', 'deny');
  });

  it('结束后显示允许或拒绝状态，隐藏脚本和风险提示，仅允许时展示输出', () => {
    const { container, rerender } = renderWithProviders(
      <ShellCard part={base} onApprove={vi.fn(async () => undefined)} />,
    );
    expect(screen.queryByText('无输出')).not.toBeInTheDocument();

    const allowed: ChatPart = {
      ...base,
      approvalStatus: 'allowed',
      toolStatus: 'success',
      output: '检查通过',
    };
    const onApprove = vi.fn(async () => undefined);
    rerender(<ShellCard part={allowed} onApprove={onApprove} />);
    expect(screen.getByText('已允许')).toBeInTheDocument();
    expect(screen.getByText('检查通过').closest('.ant-card-body')).not.toBeNull();
    expect(container.querySelector('.ant-divider-dashed')).not.toBeNull();
    expect(screen.queryByRole('button', { name: '允许' })).not.toBeInTheDocument();
    expect(screen.getByText('bash tools/check.sh')).toBeInTheDocument();
    expect(screen.queryByText('tools/check.sh')).not.toBeInTheDocument();
    expect(screen.queryByText('命令或附带脚本可能访问受保护的凭据位置')).not.toBeInTheDocument();

    rerender(
      <ShellCard
        part={{ ...base, approvalStatus: 'denied', toolStatus: 'success' }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(screen.getByText('已拒绝')).toBeInTheDocument();
    expect(screen.queryByText('无输出')).not.toBeInTheDocument();
  });

  it('没有审批信息时从调用参数展示命令，结束后展示结果', () => {
    const part: ChatPart = {
      ...base,
      approval: undefined,
      approvalStatus: undefined,
      arguments: '{"command":"npm test"}',
    };
    const onApprove = vi.fn(async () => undefined);
    const { rerender } = renderWithProviders(<ShellCard part={part} onApprove={onApprove} />);
    expect(screen.getByText('npm test')).toBeInTheDocument();
    expect(screen.queryByText('审批')).not.toBeInTheDocument();
    expect(screen.queryByText('正在等待输出…')).not.toBeInTheDocument();

    rerender(
      <ShellCard
        part={{ ...part, toolStatus: 'error', output: '当前模式不能执行命令' }}
        onApprove={onApprove}
      />,
    );
    expect(screen.getByText('npm test')).toBeInTheDocument();
    expect(screen.getByText('当前模式不能执行命令')).toBeInTheDocument();
    expect(shellCommand({ ...part, arguments: 'oops' })).toBeUndefined();
    expect(shellCommand({ ...part, arguments: '{}' })).toBeUndefined();
    expect(shellCommand({ ...part, arguments: undefined })).toBeUndefined();
  });
});
