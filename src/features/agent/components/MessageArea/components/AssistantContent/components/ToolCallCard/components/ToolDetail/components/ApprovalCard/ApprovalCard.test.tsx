import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@tests/render';
import { describe, expect, it, vi } from 'vitest';
import type { ChatPart } from '../../../../../../../../../../types';
import ApprovalCard from './ApprovalCard';

const base: ChatPart = {
  id: 'part-1',
  kind: 'tool',
  text: '',
  startedAt: 1,
  endedAt: null,
  callId: 'c1',
  name: 'read_file',
  workspaceRoot: 'C:\\work',
  toolStatus: 'loading',
  approval: {
    kind: 'outsideRead',
    path: 'C:\\secret\\config.toml',
    scope: 'file',
    validity: '本次运行期间有效',
    risks: ['该位置可能包含敏感配置'],
  },
  approvalStatus: 'pending',
};

describe('ApprovalCard', () => {
  it('展示区外读取信息和风险提示，按钮统一为允许与拒绝', async () => {
    const user = userEvent.setup();
    const onApprove = vi.fn(async () => undefined);
    renderWithProviders(<ApprovalCard part={base} onApprove={onApprove} />);
    expect(screen.getByText('C:\\secret\\config.toml').parentElement).toHaveTextContent(
      '需要读取 C:\\secret\\config.toml 文件',
    );
    expect(screen.getByText('审批').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.getByText('本次运行期间有效').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.queryByText('区外读取')).not.toBeInTheDocument();
    expect(screen.queryByText('仅此文件')).not.toBeInTheDocument();
    expect(screen.getByText('该位置可能包含敏感配置')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '允许' }));
    expect(onApprove).toHaveBeenCalledWith('c1', 'allow');
    await user.click(screen.getByRole('button', { name: '拒绝' }));
    expect(onApprove).toHaveBeenCalledWith('c1', 'deny');
  });

  it('目录读取审批把有效期写在标题后，不再写目录范围', () => {
    renderWithProviders(
      <ApprovalCard
        part={{
          ...base,
          name: 'list_dir',
          approval: {
            kind: 'outsideRead',
            path: 'C:\\secret',
            scope: 'directory',
            validity: '本次运行期间有效',
            risks: [],
          },
        }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(screen.getByText('C:\\secret').parentElement).toHaveTextContent(
      '需要读取 C:\\secret 目录',
    );
    expect(screen.getByText('本次运行期间有效').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.queryByText('目录及其全部内容')).not.toBeInTheDocument();
  });

  it('结束后显示允许或拒绝状态且不再提供按钮', () => {
    const { container, rerender } = renderWithProviders(
      <ApprovalCard part={base} onApprove={vi.fn(async () => undefined)} />,
    );
    rerender(
      <ApprovalCard
        part={{ ...base, approvalStatus: 'denied' }}
        onApprove={vi.fn(async () => undefined)}
        result="用户拒绝了访问"
      />,
    );
    expect(screen.getByText('已拒绝')).toBeInTheDocument();
    expect(screen.getByText('本次运行期间有效').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.queryByRole('button', { name: '允许' })).not.toBeInTheDocument();
    expect(screen.getByText('用户拒绝了访问')).toBeInTheDocument();
    expect(container.querySelector('.ant-divider-dashed')).not.toBeNull();
  });

  it('展示区外修改信息，审批前后路径都可点击', () => {
    const part: ChatPart = {
      ...base,
      name: 'edit_file',
      approval: {
        kind: 'outsideWrite',
        path: 'C:\\secret\\a.txt',
        change: { path: 'C:\\secret\\a.txt', oldText: 'a', newText: 'b' },
        validity: '仅本次有效',
        risks: [],
      },
      approvalStatus: 'allowed',
    };
    const onApprove = vi.fn(async () => undefined);
    const { container, rerender } = renderWithProviders(
      <ApprovalCard part={{ ...part, approvalStatus: 'pending' }} onApprove={onApprove} />,
    );
    expect(screen.getByText('审批').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.getByText('C:\\secret\\a.txt').parentElement).toHaveTextContent(
      '需要编辑 C:\\secret\\a.txt 文件',
    );
    expect(screen.getByText('仅本次有效').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.queryByText('区外修改')).not.toBeInTheDocument();
    expect(container.querySelector('a')).toHaveTextContent('C:\\secret\\a.txt');
    rerender(<ApprovalCard part={part} onApprove={onApprove} />);
    expect(screen.getByText('已允许')).toBeInTheDocument();
    expect(container.querySelector('a')).toHaveTextContent('C:\\secret\\a.txt');
    expect(screen.getByText('仅本次有效').closest('.ant-card-head-title')).not.toBeNull();
    rerender(
      <ApprovalCard part={{ ...part, approvalStatus: 'cancelled' }} onApprove={onApprove} />,
    );
    expect(screen.getByText('已取消')).toBeInTheDocument();
  });
});
