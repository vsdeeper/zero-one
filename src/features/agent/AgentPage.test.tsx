import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';
import AgentPage from './AgentPage';
import type { AgentChatController } from './hooks/use-agent-chat';

const OriginalResizeObserver = window.ResizeObserver;

/** 模拟浏览器：observe 后立刻回调，用来暴露重复绑定造成的同步循环 */
class ImmediateResizeObserver {
  private readonly callback: ResizeObserverCallback;

  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
  }

  observe(): void {
    this.callback([], this as unknown as ResizeObserver);
  }

  unobserve(): void {}
  disconnect(): void {}
}

function createChat(overrides: Partial<AgentChatController> = {}): AgentChatController {
  return {
    messages: [],
    draft: '',
    setDraft: vi.fn(),
    running: false,
    modelOptions: [
      {
        value: 'deepseek::deepseek-flash',
        label: 'Flash',
        providerId: 'deepseek',
        modelId: 'deepseek-flash',
      },
    ],
    modelValue: 'deepseek::deepseek-flash',
    setSelectedModel: vi.fn(),
    reasoningOptions: [
      { value: 'low', label: 'low' },
      { value: 'high', label: 'high' },
      { value: 'off', label: 'off' },
    ],
    reasoningValue: 'high',
    setSelectedReasoning: vi.fn(),
    cascaderOptions: [
      {
        value: 'deepseek::deepseek-flash',
        label: 'Flash',
        title: '',
        children: [
          { value: 'low', label: 'low', title: '' },
          { value: 'high', label: 'high', title: '' },
          { value: 'off', label: 'off', title: '' },
        ],
      },
    ],
    cascaderValue: ['deepseek::deepseek-flash', 'high'],
    setCascaderValue: vi.fn(),
    send: vi.fn(async () => undefined),
    cancel: vi.fn(async () => undefined),
    ...overrides,
  };
}

describe('AgentPage', () => {
  beforeEach(() => {
    window.ResizeObserver = ImmediateResizeObserver as unknown as typeof ResizeObserver;
    globalThis.ResizeObserver = window.ResizeObserver;
  });

  afterEach(() => {
    vi.useRealTimers();
    window.ResizeObserver = OriginalResizeObserver;
    globalThis.ResizeObserver = OriginalResizeObserver;
  });

  it('空会话展示欢迎与快捷提示，点击提示会发送', async () => {
    const user = userEvent.setup();
    const chat = createChat();
    renderWithProviders(<AgentPage chat={chat} />);

    expect(screen.getByText('开始一段对话')).toBeInTheDocument();
    await user.click(screen.getByText('解释这段代码'));
    expect(chat.send).toHaveBeenCalledWith('解释这段代码');
  });

  it('有消息时渲染用户与助手内容', () => {
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '你好', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'r1',
              kind: 'reasoning',
              text: '先想一下',
              startedAt: 0,
              endedAt: 1000,
            },
            { id: 't1', kind: 'text', text: '**答复**', startedAt: 1000, endedAt: 2000 },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 2000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} />);
    expect(screen.getByText('你好')).toBeInTheDocument();
    expect(screen.getByText('已完成 用时 2秒')).toBeInTheDocument();
    expect(screen.getByText('思考了 1秒')).toBeInTheDocument();
    expect(screen.getByText('答复')).toBeInTheDocument();
    expect(screen.getByText('你好').closest('.ant-bubble')).toHaveClass('ant-bubble-end');
    const assistantBubble = screen.getByText('答复').closest('.ant-bubble');
    expect(assistantBubble).toHaveClass('ant-bubble-start');
    expect(assistantBubble?.getAttribute('style')).toContain('padding-inline-end: 0px');
    expect(assistantBubble?.querySelector('.ant-bubble-body')?.getAttribute('style')).toContain(
      'width: 100%',
    );
    expect(assistantBubble?.querySelector('.ant-bubble-content')?.getAttribute('style')).toContain(
      'width: 100%',
    );
    expect(assistantBubble?.querySelector('.ant-bubble-content')).toHaveClass(
      'ant-bubble-content-borderless',
    );
    expect(screen.getByText('你好').closest('.ant-bubble-content')).toHaveClass(
      'ant-bubble-content-filled',
    );
  });

  it('输入框展示当前草稿', () => {
    renderWithProviders(<AgentPage chat={createChat({ draft: 'rust 怎么样' })} />);
    expect(screen.getByPlaceholderText('请输入')).toHaveValue('rust 怎么样');
  });

  it('模型选择在底部且不展示“模型”标签', () => {
    renderWithProviders(<AgentPage chat={createChat()} />);
    expect(screen.queryByText('模型')).not.toBeInTheDocument();
    expect(screen.getByRole('combobox')).toBeInTheDocument();
    expect(screen.getByText('Flash / high')).toBeInTheDocument();
    expect(screen.getByText('Flash / high').closest('.ant-select-content')).not.toHaveAttribute(
      'title',
    );
    expect(screen.getByRole('button', { name: '更多操作' })).toHaveClass('ant-btn-variant-filled');
  });

  it('模型选择不展示清除按钮', () => {
    const { container } = renderWithProviders(<AgentPage chat={createChat()} />);
    expect(container.querySelector('.ant-select-clear')).toBeNull();
  });

  it('级联可展开模型下的推理档位', async () => {
    const user = userEvent.setup();
    const chat = createChat();
    renderWithProviders(<AgentPage chat={chat} />);
    await user.click(screen.getByRole('combobox'));
    await user.click(await screen.findByText('Flash'));
    await user.click(await screen.findByText('low'));
    expect(chat.setCascaderValue).toHaveBeenCalledWith(['deepseek::deepseek-flash', 'low']);
  });

  it('打开级联后第一列上方显示弱化的模型标题', async () => {
    const user = userEvent.setup();
    renderWithProviders(<AgentPage chat={createChat()} />);
    await user.click(screen.getByRole('combobox'));
    expect(await screen.findByText('模型')).toBeInTheDocument();
  });

  it('展开带推理的模型后第二列上方显示推理等级标题', async () => {
    const user = userEvent.setup();
    renderWithProviders(<AgentPage chat={createChat()} />);
    await user.click(screen.getByRole('combobox'));
    await user.click(await screen.findByText('Flash'));
    expect(await screen.findByText('推理等级')).toBeInTheDocument();
  });

  it('多段思考按流式顺序穿插在正文之间', () => {
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '继续', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'r1',
              kind: 'reasoning',
              text: '先看结构',
              startedAt: 0,
              endedAt: 1000,
            },
            { id: 't1', kind: 'text', text: '中间结论', startedAt: 1000, endedAt: 1500 },
            {
              id: 'r2',
              kind: 'reasoning',
              text: '再核对细节',
              startedAt: 1500,
              endedAt: 3500,
            },
            { id: 't2', kind: 'text', text: '最终答复', startedAt: 3500, endedAt: 4000 },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 4000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} />);

    const titles = screen.getAllByText(/思考了 \d+秒/);
    expect(titles).toHaveLength(2);
    expect(titles[0]).toHaveTextContent('思考了 1秒');
    expect(titles[1]).toHaveTextContent('思考了 2秒');

    const assistantText = screen.getByText('中间结论').closest('.ant-bubble')?.textContent ?? '';
    expect(assistantText.indexOf('思考了 1秒')).toBeLessThan(assistantText.indexOf('中间结论'));
    expect(assistantText.indexOf('中间结论')).toBeLessThan(assistantText.indexOf('思考了 2秒'));
    expect(assistantText.indexOf('思考了 2秒')).toBeLessThan(assistantText.indexOf('最终答复'));
    expect(screen.getByText('已完成 用时 4秒')).toBeInTheDocument();
  });

  it('外层折叠只收起思考，正文仍展示', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '你好', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'r1',
              kind: 'reasoning',
              text: '先想一下',
              startedAt: 0,
              endedAt: 1000,
            },
            { id: 't1', kind: 'text', text: '答复正文', startedAt: 1000, endedAt: 8000 },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 8000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} />);

    expect(screen.getByText('思考了 1秒')).toBeInTheDocument();
    expect(screen.getByText('答复正文')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '已完成 用时 8秒' }));
    expect(screen.queryByText('思考了 1秒')).not.toBeInTheDocument();
    expect(screen.getByText('答复正文')).toBeInTheDocument();
  });

  it('进行中展示本轮累计用时', () => {
    vi.useFakeTimers();
    vi.setSystemTime(8000);
    const chat = createChat({
      running: true,
      messages: [
        { id: '1', role: 'user', content: '你好', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [],
          streaming: true,
          startedAt: 0,
          endedAt: null,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} />);
    expect(screen.getByText('工作中 用时 8秒')).toBeInTheDocument();
  });

  it('模型未开启推理时级联只有模型一级', () => {
    renderWithProviders(
      <AgentPage
        chat={createChat({
          reasoningOptions: [],
          reasoningValue: undefined,
          cascaderOptions: [{ value: 'deepseek::deepseek-flash', label: 'Flash', title: '' }],
          cascaderValue: ['deepseek::deepseek-flash'],
        })}
      />,
    );
    expect(screen.getByText('Flash')).toBeInTheDocument();
    expect(screen.queryByText('Flash / high')).not.toBeInTheDocument();
  });

  it('未开启推理时下拉不显示推理等级标题', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <AgentPage
        chat={createChat({
          reasoningOptions: [],
          reasoningValue: undefined,
          cascaderOptions: [{ value: 'deepseek::deepseek-flash', label: 'Flash', title: '' }],
          cascaderValue: ['deepseek::deepseek-flash'],
        })}
      />,
    );
    await user.click(screen.getByRole('combobox'));
    expect(await screen.findByText('模型')).toBeInTheDocument();
    expect(screen.queryByText('推理等级')).not.toBeInTheDocument();
  });

  it('未配置模型时提示去设置', () => {
    renderWithProviders(
      <AgentPage
        chat={createChat({
          modelOptions: [],
          modelValue: undefined,
          reasoningOptions: [],
          reasoningValue: undefined,
          cascaderOptions: [],
          cascaderValue: undefined,
        })}
      />,
    );
    expect(
      screen.getByPlaceholderText('请先在设置中添加模型供应商和可用模型。'),
    ).toBeInTheDocument();
    expect(screen.queryByText('请先在设置中添加模型供应商和可用模型。')).not.toBeInTheDocument();
    expect(screen.queryByPlaceholderText('请输入')).not.toBeInTheDocument();
    expect(screen.getByText('暂无可选模型')).toBeInTheDocument();
    expect(screen.queryByText('请选择')).not.toBeInTheDocument();
  });
});
