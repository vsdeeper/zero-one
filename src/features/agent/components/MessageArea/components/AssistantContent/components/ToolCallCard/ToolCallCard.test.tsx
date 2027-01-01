import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { renderWithProviders } from '@tests/render';
import { describe, expect, it, vi } from 'vitest';
import type { ChatPart } from '../../../../../../types';
import durationTextStyles from '../DurationText/DurationText.module.css';
import { AUTO_COLLAPSE_DELAY_MS } from '../../constants';
import ToolCallCard from './ToolCallCard';
import { formatShellDescription, isToolTiming } from './utils';

const shell: ChatPart = {
  id: 'part-1',
  kind: 'tool',
  text: '',
  startedAt: 1,
  endedAt: 2,
  callId: 'c1',
  name: 'run_shell',
  arguments: JSON.stringify({ command: '\nnpm test\nnpm run build' }),
  toolStatus: 'error',
  output: '命令退出码：1',
  meta: { kind: 'shell', exitCode: 1, timedOut: false, cancelled: false },
};

describe('ToolCallCard', () => {
  it('执行命令展开和收起时描述不变，标题只显示工具名和耗时', async () => {
    const user = userEvent.setup();
    const { container } = renderWithProviders(
      <ToolCallCard part={shell} onApprove={vi.fn(async () => undefined)} />,
    );
    const description = () => container.querySelector('.ant-thought-chain-node-description');
    expect(description()?.textContent).toBe('以当前账号权限运行命令');
    expect(container.querySelector('.ant-thought-chain-node-title')?.textContent).toBe(
      '执行命令1毫秒',
    );
    await user.click(screen.getByText('执行命令'));
    expect(container.querySelector('.ant-card')).not.toBeNull();
    expect(description()?.textContent).toBe('以当前账号权限运行命令');
  });

  it('拒绝执行命令时在卡片标题右侧显示已拒绝', async () => {
    const user = userEvent.setup();
    const denied: ChatPart = {
      ...shell,
      meta: undefined,
      approval: {
        kind: 'shell',
        command: 'npm test',
        timeoutSeconds: 120,
        scripts: [],
        risks: [],
      },
      approvalStatus: 'denied',
    };
    const { container } = renderWithProviders(
      <ToolCallCard part={denied} onApprove={vi.fn(async () => undefined)} />,
    );
    expect(container.querySelector('.ant-card')).toBeNull();
    await user.click(screen.getByText('执行命令'));
    expect(screen.getByText('已拒绝').closest('.ant-card-extra')).not.toBeNull();
  });

  it('执行命令的说明放在描述里，审批结束后保持不变', () => {
    const pending: ChatPart = {
      ...shell,
      toolStatus: 'loading',
      output: undefined,
      meta: undefined,
      approval: {
        kind: 'shell',
        command: 'npm test',
        timeoutSeconds: 120,
        scripts: [],
        risks: [],
      },
      approvalStatus: 'pending',
    };
    const onApprove = vi.fn(async () => undefined);
    const { rerender } = renderWithProviders(<ToolCallCard part={pending} onApprove={onApprove} />);
    const description = screen.getByText('以当前账号权限运行命令 · 120 秒超时终止');
    expect(description.closest('.ant-thought-chain-node-description')).not.toBeNull();
    if (pending.approval?.kind !== 'shell') throw new Error('审批类型错误');
    expect(
      formatShellDescription({
        ...pending,
        approval: { ...pending.approval, timeoutSeconds: 3 },
      }),
    ).toEqual([{ text: '以当前账号权限运行命令 · 3 秒超时终止' }]);

    rerender(
      <ToolCallCard
        part={{ ...pending, approvalStatus: 'allowed', toolStatus: 'success', output: 'ok' }}
        onApprove={onApprove}
      />,
    );
    expect(screen.getByText('以当前账号权限运行命令 · 120 秒超时终止')).toBeInTheDocument();
  });

  it('提问等待时不展开题目，作答后先保持展开再自动收起', async () => {
    const waiting: ChatPart = {
      id: 'part-q',
      kind: 'tool',
      text: '',
      startedAt: 1,
      endedAt: null,
      callId: 'q1',
      name: 'ask_question',
      toolStatus: 'loading',
      questions: [
        {
          question: '先做哪个功能？',
          options: [
            { label: '简历模板', recommended: false },
            { label: '简历样本', recommended: false },
          ],
          multiSelect: false,
        },
      ],
    };
    const onApprove = vi.fn(async () => undefined);
    const { rerender } = renderWithProviders(<ToolCallCard part={waiting} onApprove={onApprove} />);
    expect(screen.getByText('提问')).toBeInTheDocument();
    expect(screen.queryByText('先做哪个功能？')).not.toBeInTheDocument();

    rerender(
      <ToolCallCard
        part={{
          ...waiting,
          toolStatus: 'success',
          endedAt: 2,
          questionAnswers: [{ questionIndex: 0, selected: [0], other: null, skipped: false }],
        }}
        onApprove={onApprove}
      />,
    );
    expect(screen.getByText('先做哪个功能？')).toBeInTheDocument();
    expect(screen.getByText('A. 简历模板')).toBeInTheDocument();
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    await waitFor(() => expect(screen.queryByText('先做哪个功能？')).not.toBeInTheDocument());
  });

  it('命令成功结束后先保持展开再自动收起，失败时保持展开', async () => {
    const user = userEvent.setup();
    const running: ChatPart = {
      ...shell,
      toolStatus: 'loading',
      endedAt: null,
      output: undefined,
      meta: undefined,
      approval: {
        kind: 'shell',
        command: 'npm test',
        timeoutSeconds: 120,
        scripts: [],
        risks: [],
      },
      approvalStatus: 'allowed',
    };
    const onApprove = vi.fn(async () => undefined);
    const { container, rerender } = renderWithProviders(
      <ToolCallCard part={running} onApprove={onApprove} />,
    );
    expect(container.querySelector('.ant-card')).not.toBeNull();

    rerender(
      <ToolCallCard
        part={{ ...running, toolStatus: 'success', endedAt: 2, output: 'ok' }}
        onApprove={onApprove}
      />,
    );
    expect(container.querySelector('.ant-card')).not.toBeNull();
    expect(container.querySelector('.ant-motion-collapse-leave')).toBeNull();
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, 200);
      });
    });
    expect(container.querySelector('.ant-motion-collapse-leave')).toBeNull();
    expect(container.querySelector('.ant-card')).not.toBeNull();
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    await waitFor(() => expect(container.querySelector('.ant-card')).toBeNull());
    await user.click(screen.getByText('执行命令'));
    expect(container.querySelector('.ant-card')).not.toBeNull();
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    expect(container.querySelector('.ant-card')).not.toBeNull();

    const failedView = renderWithProviders(
      <ToolCallCard
        part={{ ...running, toolStatus: 'error', endedAt: 2, output: 'boom' }}
        onApprove={onApprove}
      />,
    );
    expect(failedView.getByText('boom')).toBeInTheDocument();
    expect(failedView.container.querySelector('.ant-card')).not.toBeNull();
  });

  it('已经成功结束的命令卡片首次渲染时直接收起', () => {
    const succeeded: ChatPart = {
      ...shell,
      toolStatus: 'success',
      output: 'ok',
      meta: { kind: 'shell', exitCode: 0, timedOut: false, cancelled: false },
      approval: {
        kind: 'shell',
        command: 'npm test',
        timeoutSeconds: 120,
        scripts: [],
        risks: [],
      },
      approvalStatus: 'allowed',
    };
    const { container } = renderWithProviders(
      <ToolCallCard part={succeeded} onApprove={vi.fn(async () => undefined)} />,
    );
    expect(container.querySelector('.ant-card')).toBeNull();
  });

  it('拒绝或允许成功的区外读取先保持展开再自动收起，允许后失败时保持展开', async () => {
    const user = userEvent.setup();
    const pending: ChatPart = {
      id: 'part-out',
      kind: 'tool',
      text: '',
      startedAt: 1,
      endedAt: null,
      callId: 'c-out',
      name: 'read_file',
      arguments: JSON.stringify({ path: 'C:\\secret\\config.toml' }),
      workspaceRoot: 'C:\\work',
      toolStatus: 'loading',
      approval: {
        kind: 'outsideRead',
        path: 'C:\\secret\\config.toml',
        scope: 'file',
        validity: '本次运行期间有效',
        risks: [],
      },
      approvalStatus: 'pending',
    };
    const onApprove = vi.fn(async () => undefined);
    const { container, rerender } = renderWithProviders(
      <ToolCallCard part={pending} onApprove={onApprove} />,
    );
    expect(container.querySelector('.ant-card')).not.toBeNull();

    rerender(
      <ToolCallCard
        part={{
          ...pending,
          approvalStatus: 'denied',
          toolStatus: 'error',
          endedAt: 2,
          output: '用户拒绝访问 C:\\secret\\config.toml',
        }}
        onApprove={onApprove}
      />,
    );
    expect(container.querySelector('.ant-card')).not.toBeNull();
    expect(screen.getByText('已拒绝')).toBeInTheDocument();
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    await waitFor(() => expect(container.querySelector('.ant-card')).toBeNull());
    await user.click(screen.getByText('读取文件'));
    expect(screen.getByText('已拒绝')).toBeInTheDocument();

    const allowed = renderWithProviders(<ToolCallCard part={pending} onApprove={onApprove} />);
    allowed.rerender(
      <ToolCallCard
        part={{
          ...pending,
          approvalStatus: 'allowed',
          toolStatus: 'success',
          endedAt: 2,
          output: '    1|ok',
        }}
        onApprove={onApprove}
      />,
    );
    expect(allowed.container.querySelector('.ant-card')).not.toBeNull();
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    await waitFor(() => expect(allowed.container.querySelector('.ant-card')).toBeNull());

    const failed = renderWithProviders(
      <ToolCallCard
        part={{
          ...pending,
          approvalStatus: 'allowed',
          toolStatus: 'error',
          endedAt: 2,
          output: '读取失败',
        }}
        onApprove={onApprove}
      />,
    );
    expect(failed.getByText('读取失败')).toBeInTheDocument();
    expect(failed.container.querySelector('.ant-card')).not.toBeNull();
  });

  it('等待审批时取消后先保持展开再自动收起', async () => {
    const pending: ChatPart = {
      ...shell,
      toolStatus: 'loading',
      endedAt: null,
      output: undefined,
      meta: undefined,
      approval: {
        kind: 'shell',
        command: 'npm test',
        timeoutSeconds: 120,
        scripts: [],
        risks: [],
      },
      approvalStatus: 'pending',
    };
    const onApprove = vi.fn(async () => undefined);
    const { container, rerender } = renderWithProviders(
      <ToolCallCard part={pending} onApprove={onApprove} />,
    );
    rerender(
      <ToolCallCard
        part={{
          ...pending,
          approvalStatus: 'cancelled',
          toolStatus: 'error',
          endedAt: 2,
          output: '已取消',
        }}
        onApprove={onApprove}
      />,
    );
    expect(container.querySelector('.ant-card')).not.toBeNull();
    expect(screen.getByText('已取消')).toBeInTheDocument();
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    await waitFor(() => expect(container.querySelector('.ant-card')).toBeNull());
  });

  it('历史里已拒绝或已成功的审批卡首次渲染时直接收起', () => {
    const denied = renderWithProviders(
      <ToolCallCard
        part={{
          id: 'part-out',
          kind: 'tool',
          text: '',
          startedAt: 1,
          endedAt: 2,
          callId: 'c-out',
          name: 'read_file',
          arguments: JSON.stringify({ path: 'C:\\secret\\config.toml' }),
          workspaceRoot: 'C:\\work',
          toolStatus: 'error',
          output: '用户拒绝访问 C:\\secret\\config.toml',
          approval: {
            kind: 'outsideRead',
            path: 'C:\\secret\\config.toml',
            scope: 'file',
            validity: '本次运行期间有效',
            risks: [],
          },
          approvalStatus: 'denied',
        }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(denied.container.querySelector('.ant-card')).toBeNull();

    const succeeded = renderWithProviders(
      <ToolCallCard
        part={{
          id: 'part-out-ok',
          kind: 'tool',
          text: '',
          startedAt: 1,
          endedAt: 2,
          callId: 'c-out-ok',
          name: 'read_file',
          arguments: JSON.stringify({ path: 'C:\\secret\\config.toml' }),
          workspaceRoot: 'C:\\work',
          toolStatus: 'success',
          output: '    1|ok',
          approval: {
            kind: 'outsideRead',
            path: 'C:\\secret\\config.toml',
            scope: 'file',
            validity: '本次运行期间有效',
            risks: [],
          },
          approvalStatus: 'allowed',
        }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(succeeded.container.querySelector('.ant-card')).toBeNull();
  });

  it('区外审批把操作类型写进工具卡描述，有效期写在审批标题后', () => {
    const outsideRead: ChatPart = {
      id: 'part-out',
      kind: 'tool',
      text: '',
      startedAt: 1,
      endedAt: null,
      callId: 'c-out',
      name: 'read_file',
      arguments: JSON.stringify({ path: 'C:\\secret\\config.toml' }),
      workspaceRoot: 'C:\\work',
      toolStatus: 'loading',
      approval: {
        kind: 'outsideRead',
        path: 'C:\\secret\\config.toml',
        scope: 'file',
        validity: '本次运行期间有效',
        risks: [],
      },
      approvalStatus: 'pending',
    };
    const { container, rerender } = renderWithProviders(
      <ToolCallCard part={outsideRead} onApprove={vi.fn(async () => undefined)} />,
    );
    const description = () =>
      container.querySelector('.ant-thought-chain-node-description')?.textContent;
    expect(description()).toBe('区外读取 C:\\secret\\config.toml 文件。');
    expect(screen.getByText('本次运行期间有效').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.queryByText('区外读取')).not.toBeInTheDocument();

    rerender(
      <ToolCallCard
        part={{
          ...outsideRead,
          name: 'list_dir',
          arguments: JSON.stringify({ path: 'C:\\secret' }),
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
    expect(description()).toBe('区外读取 C:\\secret 目录。');
    expect(screen.queryByText('目录及其全部内容')).not.toBeInTheDocument();

    rerender(
      <ToolCallCard
        part={{
          ...outsideRead,
          name: 'grep',
          arguments: JSON.stringify({ path: 'C:\\secret', pattern: 'token' }),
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
    expect(description()).toBe('在区外 C:\\secret 中搜索 token。');

    rerender(
      <ToolCallCard
        part={{
          ...outsideRead,
          name: 'grep',
          arguments: JSON.stringify({ path: 'C:\\secret\\config.toml', pattern: 'token' }),
          approval: {
            kind: 'outsideRead',
            path: 'C:\\secret\\config.toml',
            scope: 'file',
            validity: '本次运行期间有效',
            risks: [],
          },
        }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(description()).toBe('在区外 C:\\secret\\config.toml 中搜索 token。');

    rerender(
      <ToolCallCard
        part={{
          ...outsideRead,
          name: 'edit_file',
          arguments: JSON.stringify({
            path: 'C:\\secret\\a.txt',
            old_text: 'a',
            new_text: 'b',
          }),
          approval: {
            kind: 'outsideWrite',
            path: 'C:\\secret\\a.txt',
            change: { path: 'C:\\secret\\a.txt', oldText: 'a', newText: 'b' },
            validity: '只放行这一次',
            risks: [],
          },
        }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(description()).toBe('区外编辑 C:\\secret\\a.txt 文件。');
    expect(screen.getByText('只放行这一次').closest('.ant-card-head-title')).not.toBeNull();
    expect(screen.queryByText('区外修改')).not.toBeInTheDocument();

    rerender(
      <ToolCallCard
        part={{
          ...outsideRead,
          name: 'write_file',
          arguments: JSON.stringify({ path: 'C:\\secret\\a.txt', content: 'b' }),
          approval: {
            kind: 'outsideWrite',
            path: 'C:\\secret\\a.txt',
            change: { path: 'C:\\secret\\a.txt', oldText: null, newText: 'b' },
            validity: '只放行这一次',
            risks: [],
          },
        }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(description()).toBe('区外写入 C:\\secret\\a.txt 文件。');
    expect(screen.getByText('只放行这一次').closest('.ant-card-head-title')).not.toBeNull();

    rerender(
      <ToolCallCard
        part={{
          ...outsideRead,
          name: 'glob',
          arguments: JSON.stringify({ path: 'C:\\secret', pattern: '*.env' }),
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
    expect(description()).toBe('在区外 C:\\secret 中按文件名模式 *.env 查找文件。');

    rerender(
      <ToolCallCard
        part={{ ...outsideRead, approvalStatus: 'allowed' }}
        onApprove={vi.fn(async () => undefined)}
      />,
    );
    expect(description()).toBe('区外读取 C:\\secret\\config.toml 文件。');
    expect(screen.getByText('本次运行期间有效').closest('.ant-card-head-title')).not.toBeNull();
  });

  it('执行中实时累计耗时，等待审批和未获批准时不显示', () => {
    vi.useFakeTimers();
    try {
      const running: ChatPart = {
        ...shell,
        name: 'read_file',
        arguments: '{"path":"a.txt"}',
        startedAt: Date.now(),
        endedAt: null,
        toolStatus: 'loading',
        output: undefined,
        meta: undefined,
      };
      const { container, unmount } = renderWithProviders(
        <ToolCallCard part={running} onApprove={vi.fn(async () => undefined)} />,
      );
      const duration = () => container.querySelector(`.${durationTextStyles.duration}`);
      expect(duration()).toHaveTextContent('0毫秒');
      act(() => {
        vi.advanceTimersByTime(3000);
      });
      expect(duration()).toHaveTextContent('3秒');
      unmount();

      const waiting: ChatPart = {
        ...running,
        name: 'run_shell',
        approval: {
          kind: 'shell',
          command: 'npm test',
          timeoutSeconds: 120,
          scripts: [],
          risks: [],
        },
        approvalStatus: 'pending',
      };
      expect(isToolTiming(waiting)).toBe(false);
      expect(isToolTiming({ ...waiting, approvalStatus: 'denied', endedAt: Date.now() })).toBe(
        false,
      );
      expect(isToolTiming({ ...running, name: 'run_shell' })).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
