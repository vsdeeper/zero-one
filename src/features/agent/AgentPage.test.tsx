import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { useEffect } from 'react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';
import { setProvidersSettings } from '@/components/model-providers/store';
import type { AgentEventDto } from '@/lib/api';
import AgentPage from './AgentPage';
import { useAgentChat } from './hooks/use-agent-chat';
import type { ChatPart } from './types';
import { AUTO_COLLAPSE_DELAY_MS } from './components/MessageArea/components/AssistantContent/constants';
import assistantContentStyles from './components/MessageArea/components/AssistantContent/AssistantContent.module.css';
import durationTextStyles from './components/MessageArea/components/AssistantContent/components/DurationText/DurationText.module.css';
import pathResultStyles from './components/MessageArea/components/AssistantContent/components/ToolCallCard/components/ToolDetail/components/PathResult/PathResult.module.css';
import textResultStyles from './components/MessageArea/components/AssistantContent/components/ToolCallCard/components/ToolDetail/components/TextResult/TextResult.module.css';
import toolTextStyles from './components/MessageArea/components/AssistantContent/components/ToolCallCard/components/ToolText/ToolText.module.css';
import type { AgentChatController } from './hooks/use-agent-chat';
import type { WorkspaceDto } from '@/lib/api';

/** 说明文字中的路径拆在按钮里，按合并后的文本找到最内层的说明节点 */
function combinedTextMatcher(text: string) {
  return (_: string, element: Element | null) => {
    if (element?.textContent !== text) return false;
    return Array.from(element.children).every((child) => child.textContent !== text);
  };
}

/** 外层用时标题把状态和耗时拆在不同节点里，按合并后的文本找到最内层的标题节点 */
function findTurnTitle(text: string) {
  return screen.getByText((_, element) => {
    if (element?.textContent?.replace(/\s+/g, ' ').trim() !== text) return false;
    return Array.from(element.children).every(
      (child) => child.textContent?.replace(/\s+/g, ' ').trim() !== text,
    );
  });
}

const {
  listWorkspaces,
  addWorkspace,
  openDialog,
  openPath,
  getWorkspaceGitBranch,
  assistantRenders,
  startAgent,
  subscribeAgent,
  processPartCalls,
  toolContentCalls,
  senderRenders,
  markdownStreaming,
} = vi.hoisted(() => ({
  listWorkspaces: vi.fn(),
  addWorkspace: vi.fn(),
  openDialog: vi.fn(),
  openPath: vi.fn(),
  getWorkspaceGitBranch: vi.fn(async (): Promise<string | null> => null),
  assistantRenders: { count: 0 },
  startAgent: vi.fn(),
  subscribeAgent: vi.fn(),
  processPartCalls: [] as ChatPart[][],
  toolContentCalls: [] as { arguments?: string }[],
  senderRenders: { count: 0 },
  markdownStreaming: [] as { content: string; streaming: unknown }[],
}));

vi.mock('./components/MessageArea/components/AssistantContent', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('./components/MessageArea/components/AssistantContent')>();
  const AssistantContent = actual.default;
  return {
    default: (props: Parameters<typeof AssistantContent>[0]) => {
      assistantRenders.count += 1;
      return <AssistantContent {...props} />;
    },
  };
});

// 统计助手内容实际执行时读取的片段，外层包装组件被调用不能说明内部缓存是否跳过
vi.mock('./components/MessageArea/components/AssistantContent/utils', async (importOriginal) => {
  const actual =
    await importOriginal<
      typeof import('./components/MessageArea/components/AssistantContent/utils')
    >();
  return {
    ...actual,
    isProcessPart: (parts: ChatPart[], index: number) => {
      processPartCalls.push(parts);
      return actual.isProcessPart(parts, index);
    },
  };
});

vi.mock(
  './components/MessageArea/components/AssistantContent/components/ToolCallCard/utils',
  async (importOriginal) => {
    const actual =
      await importOriginal<
        typeof import('./components/MessageArea/components/AssistantContent/components/ToolCallCard/utils')
      >();
    return {
      ...actual,
      formatToolContent: (input: Parameters<typeof actual.formatToolContent>[0]) => {
        toolContentCalls.push(input);
        return actual.formatToolContent(input);
      },
    };
  },
);

vi.mock('./components/SenderArea/components/ModelCascader', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('./components/SenderArea/components/ModelCascader')>();
  const ModelCascader = actual.default;
  return {
    default: (props: Parameters<typeof ModelCascader>[0]) => {
      senderRenders.count += 1;
      return <ModelCascader {...props} />;
    },
  };
});

vi.mock('@ant-design/x-markdown', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@ant-design/x-markdown')>();
  const XMarkdown = actual.XMarkdown;
  return {
    ...actual,
    XMarkdown: (props: Parameters<typeof XMarkdown>[0]) => {
      markdownStreaming.push({
        content: typeof props.content === 'string' ? props.content : '',
        streaming: props.streaming,
      });
      return <XMarkdown {...props} />;
    },
  };
});

vi.mock('@/lib/api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('@/lib/api')>();
  return {
    ...actual,
    listWorkspaces,
    addWorkspace,
    openPath,
    getWorkspaceGitBranch,
    startAgent,
    subscribeAgent,
    getAgentSession: async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }),
    openAgentWorkspace: async () => ({
      id: 's1',
      workspaceId: 'chat',
      providerId: 'deepseek',
      model: 'deepseek-flash',
      mode: 'execute',
      reasoningEnabled: true,
      reasoningEffort: 'high',
      currentPlan: null,
      activeTurn: null,
      lastTurn: 0,
      pendingApproval: null,
      pendingQuestion: null,
      title: null,
    }),
    listAgentItems: async () => ({
      items: [],
      hasMore: false,
      historySeq: 0,
      activeTurn: null,
      queuedSteers: [],
    }),
    getAgentUsage: async () => ({
      inputTokens: null,
      contextWindow: 128000,
      occupancy: null,
      totals: {
        inputTokens: 0,
        outputTokens: 0,
        cacheHitTokens: null,
        cacheMissTokens: null,
      },
    }),
    updateAgentSession: async () => ({}),
  };
});

vi.mock('@tauri-apps/plugin-dialog', () => ({
  open: openDialog,
}));

const defaultWorkspace: WorkspaceDto = {
  id: 'chat',
  name: '聊天',
  rootPath: 'C:\\app\\workspaces\\chat',
  kind: 'chat',
  available: true,
  createdAt: 1767225600000,
  lastOpenedAt: 1767225600000,
};

const projectWorkspace: WorkspaceDto = {
  id: 'project',
  name: 'project',
  rootPath: 'D:\\work\\project',
  kind: 'user',
  available: false,
  createdAt: 1767225600000,
  lastOpenedAt: 1767225600000,
};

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
    usage: undefined,
    hasMoreHistory: false,
    loadMoreHistory: vi.fn(async () => undefined),
    running: false,
    runningMode: undefined,
    mode: 'execute',
    setMode: vi.fn(),
    plans: [],
    executingPlanId: undefined,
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
    workspaceId: 'chat',
    sessionTitle: undefined,
    sessionReady: true,
    openFailed: false,
    selectWorkspace: vi.fn(),
    openWorkspace: vi.fn(async () => 'chat'),
    send: vi.fn(async () => true),
    executePlan: vi.fn(async () => true),
    loadPlan: vi.fn(async () => undefined),
    cancel: vi.fn(async () => undefined),
    pendingQuestion: undefined,
    questionDrafts: [],
    updateQuestionDraft: vi.fn(),
    submitQuestionAnswers: vi.fn(async () => true),
    approve: vi.fn(async () => undefined),
    reloadFromStore: vi.fn(),
    ...overrides,
  };
}

function modelCombobox(): HTMLElement {
  const comboboxes = screen.getAllByRole('combobox');
  const model = comboboxes.find((item) => item.getAttribute('aria-label') !== '工作区');
  if (!model) throw new Error('未找到模型选择');
  return model;
}

describe('AgentPage', () => {
  beforeEach(() => {
    window.ResizeObserver = ImmediateResizeObserver as unknown as typeof ResizeObserver;
    globalThis.ResizeObserver = window.ResizeObserver;
    listWorkspaces.mockReset();
    addWorkspace.mockReset();
    openDialog.mockReset();
    listWorkspaces.mockResolvedValue([defaultWorkspace, projectWorkspace]);
    startAgent.mockReset();
    getWorkspaceGitBranch.mockReset();
    getWorkspaceGitBranch.mockResolvedValue(null);
    processPartCalls.length = 0;
    toolContentCalls.length = 0;
    senderRenders.count = 0;
    markdownStreaming.length = 0;
  });

  afterEach(() => {
    vi.useRealTimers();
    window.ResizeObserver = OriginalResizeObserver;
    globalThis.ResizeObserver = OriginalResizeObserver;
  });

  it('有 git 分支时在输入区左侧展示当前分支', async () => {
    getWorkspaceGitBranch.mockResolvedValue('feature/harness-m5');
    renderWithProviders(
      <AgentPage
        chat={createChat()}
        workspace={{ ...projectWorkspace, available: true }}
        unavailable={false}
      />,
    );
    expect(
      await screen.findByRole('button', { name: '当前分支 feature/harness-m5' }),
    ).toBeInTheDocument();
  });

  it('空会话不展示欢迎与快捷提示', () => {
    const chat = createChat();
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);

    expect(screen.queryByText('开始一段对话')).not.toBeInTheDocument();
    expect(screen.queryByText('你可以这样问')).not.toBeInTheDocument();
    expect(screen.queryByText('解释这段代码')).not.toBeInTheDocument();
  });

  it('有消息时渲染用户与助手内容', async () => {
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
    const user = userEvent.setup();
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(screen.getByText('你好')).toBeInTheDocument();
    expect(findTurnTitle('已完成 2秒')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '已完成 2秒' }));
    const thinkTitle = document.querySelector('.ant-think-status-text');
    expect(thinkTitle).toHaveTextContent('思考了 1秒');
    expect(thinkTitle?.closest('.ant-think')).toHaveClass(assistantContentStyles.think);
    const thinkDuration = thinkTitle?.querySelector(`.${durationTextStyles.duration}`);
    expect(thinkDuration).toHaveClass('ant-flex');
    expect(thinkDuration).toHaveTextContent('1秒');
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

  it('输入框展示当前草稿', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    const input = await screen.findByRole('textbox');
    await user.type(input, 'rust 怎么样');
    expect(input).toHaveValue('rust 怎么样');
  });

  it('模型选择在底部且不展示“模型”标签', () => {
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    expect(screen.queryByText('模型')).not.toBeInTheDocument();
    expect(screen.getAllByRole('combobox')).toHaveLength(1);
    expect(screen.getByText('Flash / high')).toBeInTheDocument();
    expect(screen.getByText('Flash / high').closest('.ant-select-content')).not.toHaveAttribute(
      'title',
    );
    const moreActions = screen.getByRole('button', { name: '更多操作' });
    expect(moreActions).toHaveClass('ant-btn-variant-filled');
    expect(moreActions.getAttribute('style')).toContain('border-color: transparent');
  });

  it('没有可用模型时更多操作按钮禁用，仍保持填充样式且无边框', () => {
    renderWithProviders(
      <AgentPage
        chat={createChat({
          modelOptions: [],
          cascaderOptions: [],
          cascaderValue: undefined,
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );
    const moreActions = screen.getByRole('button', { name: '更多操作' });
    expect(moreActions).toBeDisabled();
    expect(moreActions).toHaveClass('ant-btn-variant-filled');
    expect(moreActions.getAttribute('style')).toContain('border-color: transparent');
  });

  it('模型选择不展示清除按钮', () => {
    const { container } = renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    expect(container.querySelector('.ant-select-clear')).toBeNull();
  });

  it('级联可展开模型下的推理档位', async () => {
    const user = userEvent.setup();
    const chat = createChat();
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await user.click(modelCombobox());
    await user.click(await screen.findByText('Flash'));
    await user.click(await screen.findByText('low'));
    expect(chat.setCascaderValue).toHaveBeenCalledWith(['deepseek::deepseek-flash', 'low']);
  });

  it('打开级联后第一列上方显示弱化的模型标题', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    await user.click(modelCombobox());
    expect(await screen.findByText('模型')).toBeInTheDocument();
  });

  it('展开带推理的模型后第二列上方显示推理等级标题', async () => {
    const user = userEvent.setup();
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    await user.click(modelCombobox());
    await user.click(await screen.findByText('Flash'));
    expect(await screen.findByText('推理等级')).toBeInTheDocument();
  });

  it('多段思考按流式顺序穿插在正文之间', async () => {
    const user = userEvent.setup();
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
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await user.click(screen.getByRole('button', { name: '已完成 4秒' }));

    const titles = Array.from(document.querySelectorAll('.ant-think-status-text'));
    expect(titles).toHaveLength(2);
    expect(titles[0]).toHaveTextContent('思考了 1秒');
    expect(titles[1]).toHaveTextContent('思考了 2秒');

    const assistantText = screen.getByText('中间结论').closest('.ant-bubble')?.textContent ?? '';
    expect(assistantText.indexOf('思考了 1秒')).toBeLessThan(assistantText.indexOf('中间结论'));
    expect(assistantText.indexOf('中间结论')).toBeLessThan(assistantText.indexOf('思考了 2秒'));
    expect(assistantText.indexOf('思考了 2秒')).toBeLessThan(assistantText.indexOf('最终答复'));
    expect(findTurnTitle('已完成 4秒')).toBeInTheDocument();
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
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);

    expect(document.querySelector('.ant-think-status-text')).toBeNull();
    expect(screen.getByText('答复正文')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '已完成 8秒' }));
    expect(document.querySelector('.ant-think-status-text')).toHaveTextContent('思考了 1秒');
    expect(screen.getByText('答复正文')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '已完成 8秒' }));
    expect(document.querySelector('.ant-think-status-text')).toBeNull();
    expect(screen.getByText('答复正文')).toBeInTheDocument();
  });

  it('展开思考后开始输出答复，外层过程不再自动收起', async () => {
    const user = userEvent.setup();
    const reasoning = {
      id: 'r1',
      kind: 'reasoning' as const,
      text: '先核对目录',
      startedAt: 0,
      endedAt: 1000,
    };
    const { rerender } = renderWithProviders(
      <AgentPage
        chat={createChat({
          running: true,
          messages: [
            { id: '1', role: 'user', content: '看看项目', streaming: false },
            {
              id: '2',
              role: 'assistant',
              parts: [reasoning],
              streaming: true,
              startedAt: 0,
              endedAt: null,
            },
          ],
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );

    await user.click(screen.getByText(/思考了/));
    expect(screen.getByText('先核对目录')).toBeInTheDocument();

    rerender(
      <AgentPage
        chat={createChat({
          running: true,
          messages: [
            { id: '1', role: 'user', content: '看看项目', streaming: false },
            {
              id: '2',
              role: 'assistant',
              parts: [
                reasoning,
                { id: 't1', kind: 'text', text: '项目结论', startedAt: 1000, endedAt: null },
              ],
              streaming: true,
              startedAt: 0,
              endedAt: null,
            },
          ],
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    expect(screen.getByText(/思考了/)).toBeInTheDocument();
    expect(screen.getByText('先核对目录')).toBeInTheDocument();
    expect(screen.getByText('项目结论')).toBeInTheDocument();
  });

  it('展开工具调用后开始输出答复，外层过程不再自动收起', async () => {
    const user = userEvent.setup();
    const tool = {
      id: 'tool1',
      kind: 'tool' as const,
      text: '',
      startedAt: 0,
      endedAt: 20,
      callId: 'c1',
      name: 'list_dir',
      arguments: '{}',
      output: 'README.md',
      toolStatus: 'success' as const,
    };
    const { rerender } = renderWithProviders(
      <AgentPage
        chat={createChat({
          running: true,
          messages: [
            { id: '1', role: 'user', content: '读一下说明', streaming: false },
            {
              id: '2',
              role: 'assistant',
              parts: [tool],
              streaming: true,
              startedAt: 0,
              endedAt: null,
            },
          ],
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );

    await user.click(screen.getByText('读取目录'));
    expect(await screen.findByText('README.md')).toBeInTheDocument();

    rerender(
      <AgentPage
        chat={createChat({
          running: true,
          messages: [
            { id: '1', role: 'user', content: '读一下说明', streaming: false },
            {
              id: '2',
              role: 'assistant',
              parts: [
                tool,
                { id: 't1', kind: 'text', text: '说明结论', startedAt: 20, endedAt: null },
              ],
              streaming: true,
              startedAt: 0,
              endedAt: null,
            },
          ],
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );
    await act(async () => {
      await new Promise((resolve) => {
        window.setTimeout(resolve, AUTO_COLLAPSE_DELAY_MS);
      });
    });
    expect(screen.getByText('读取目录')).toBeInTheDocument();
    expect(screen.getByText('README.md')).toBeInTheDocument();
    expect(screen.getByText('说明结论')).toBeInTheDocument();
  });

  it('没有思考内容和工具调用时，用时标题不提供折叠按钮', () => {
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: 'react', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 't1',
              kind: 'text',
              text: 'React 是 Meta 开源的用于构建用户界面的 JavaScript 库',
              startedAt: 0,
              endedAt: 2000,
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 2000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);

    const title = findTurnTitle('已完成 2秒');
    expect(screen.queryByRole('button', { name: '已完成 2秒' })).not.toBeInTheDocument();
    expect(title.closest('button')).toBeNull();
    expect(title.parentElement?.querySelector('.anticon-down')).toBeNull();
    expect(
      screen.getByText('React 是 Meta 开源的用于构建用户界面的 JavaScript 库'),
    ).toBeInTheDocument();
  });

  it('有思考内容时，用时标题提供折叠按钮', () => {
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '你好', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            { id: 'r1', kind: 'reasoning', text: '先想一下', startedAt: 0, endedAt: 1000 },
            { id: 't1', kind: 'text', text: '答复正文', startedAt: 1000, endedAt: 2000 },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 2000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);

    const button = screen.getByRole('button', { name: '已完成 2秒' });
    expect(button.querySelector('.anticon-down')).not.toBeNull();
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
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(findTurnTitle('工作中 8秒')).toBeInTheDocument();
    expect(
      findTurnTitle('工作中 8秒').querySelector(`.${durationTextStyles.duration}`),
    ).toHaveTextContent('8秒');
    expect(screen.getByRole('status', { name: '正在等待回复' })).toBeInTheDocument();
  });

  it('助手开始输出后不再显示等待回复的加载状态', () => {
    const chat = createChat({
      running: true,
      messages: [
        { id: '1', role: 'user', content: '你好', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [{ id: 't1', kind: 'text', text: '正在回答', startedAt: 0, endedAt: null }],
          streaming: true,
          startedAt: 0,
          endedAt: null,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(screen.getByText('正在回答')).toBeInTheDocument();
    expect(screen.queryByRole('status', { name: '正在等待回复' })).not.toBeInTheDocument();
  });

  it('助手结束且没有输出时不显示等待回复的加载状态', () => {
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '你好', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [],
          streaming: false,
          startedAt: 0,
          endedAt: 1000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(screen.queryByRole('status', { name: '正在等待回复' })).not.toBeInTheDocument();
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
        workspace={defaultWorkspace}
        unavailable={false}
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
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );
    await user.click(modelCombobox());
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
        workspace={defaultWorkspace}
        unavailable={false}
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

  it('空会话不展示代码库询问说明', () => {
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    expect(screen.queryByText(/可以询问当前工作区代码库的相关问题/)).not.toBeInTheDocument();
  });

  it('聊天页不再展示工作区栏', () => {
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    expect(screen.queryByRole('combobox', { name: '工作区' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /添加工作区/ })).not.toBeInTheDocument();
  });

  it('不可用的工作区禁用输入', () => {
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={projectWorkspace} unavailable={true} />,
    );
    expect(
      screen.getByPlaceholderText('当前工作区不可用，请选择其他工作区或重新指定路径。'),
    ).toBeDisabled();
  });

  it('不可用的聊天不提示重新指定路径', () => {
    renderWithProviders(
      <AgentPage
        chat={createChat()}
        workspace={{ ...defaultWorkspace, available: false }}
        unavailable={true}
      />,
    );
    expect(screen.getByPlaceholderText('聊天目录不可用，请稍后重试。')).toBeDisabled();
  });

  it.each([
    { running: false, draft: '' },
    { running: false, draft: '   \n' },
    { running: true, draft: '' },
    { running: true, draft: '   \n' },
  ])(
    '空消息和仅含空白的消息不能发送（执行中：$running，内容：「$draft」）',
    async ({ running, draft }) => {
      const user = userEvent.setup();
      const chat = createChat({ running });
      const { container } = renderWithProviders(
        <AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />,
      );
      await screen.findByRole('textbox');
      if (draft) {
        await user.click(screen.getByRole('textbox'));
        await user.paste(draft);
      }

      if (running) {
        expect(screen.queryByRole('button', { name: '发送' })).not.toBeInTheDocument();
        expect(screen.getByRole('button', { name: '取消' })).toBeEnabled();
      } else {
        expect(
          container.querySelector<HTMLButtonElement>('.ant-sender-actions-btn.ant-btn-primary'),
        ).toBeDisabled();
      }

      await user.click(screen.getByRole('textbox'));
      await user.keyboard('{Enter}');
      expect(chat.send).not.toHaveBeenCalled();
    },
  );

  it('有内容时可以按回车发送', async () => {
    const user = userEvent.setup();
    const chat = createChat();
    const { container } = renderWithProviders(
      <AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />,
    );
    await screen.findByRole('textbox');

    const input = screen.getByRole('textbox');
    await user.type(input, '问一句');
    expect(container.querySelector('.ant-sender-actions-btn.ant-btn-primary')).toBeEnabled();
    await user.keyboard('{Enter}');
    expect(chat.send).toHaveBeenCalledWith('问一句');
    expect(input).toHaveValue('');
  });

  it('多轮对话中输入文字时消息区不重新渲染', async () => {
    const user = userEvent.setup();
    const messages: AgentChatController['messages'] = [];
    for (let index = 0; index < 6; index += 1) {
      messages.push(
        { id: `u${index}`, role: 'user', content: `问题 ${index}`, streaming: false },
        {
          id: `a${index}`,
          role: 'assistant',
          parts: [
            { id: `t${index}`, kind: 'text', text: `回答 ${index}`, startedAt: 0, endedAt: 1000 },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 1000,
        },
      );
    }
    messages.push({
      id: 's1',
      role: 'system',
      steerId: 's1',
      content: '插话内容',
      status: 'injected',
      streaming: false,
    });
    renderWithProviders(
      <AgentPage
        chat={createChat({ messages })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );
    await screen.findByRole('textbox');
    expect(screen.getByText('回答 5')).toBeInTheDocument();
    expect(screen.getByText('插话内容')).toBeInTheDocument();

    const before = assistantRenders.count;
    const input = screen.getByRole('textbox');
    await user.type(input, '继续提问');
    expect(input).toHaveValue('继续提问');
    expect(assistantRenders.count).toBe(before);
  });

  it('发送未被收下时保留输入', async () => {
    const user = userEvent.setup();
    const chat = createChat({ send: vi.fn(async () => false) });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');

    const input = screen.getByRole('textbox');
    await user.type(input, '问一句{Enter}');
    expect(chat.send).toHaveBeenCalledWith('问一句');
    expect(input).toHaveValue('问一句');
  });

  it('执行中只显示停止按钮，输入有内容时仍用于取消', async () => {
    const user = userEvent.setup();
    const chat = createChat({ running: true });
    const { container } = renderWithProviders(
      <AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />,
    );
    await screen.findByRole('textbox');
    const cancel = screen.getByRole('button', { name: '取消' });
    expect(cancel).toHaveClass('ant-sender-actions-btn-loading-button');
    expect(cancel.querySelector('rect')).not.toBeNull();
    expect(container.querySelectorAll('.ant-sender-actions-btn')).toHaveLength(1);

    const input = screen.getByRole('textbox');
    await user.type(input, '插一句');
    expect(screen.getByRole('button', { name: '取消' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: '发送' })).not.toBeInTheDocument();
    expect(container.querySelectorAll('.ant-sender-actions-btn')).toHaveLength(1);
    expect(container.querySelector('.ant-sender-actions-btn [aria-label="arrow-up"]')).toBeNull();

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(chat.cancel).toHaveBeenCalled();
    expect(chat.send).not.toHaveBeenCalled();
  });

  it('执行中输入插话后可以按回车发送', async () => {
    const user = userEvent.setup();
    const chat = createChat({ running: true });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');
    const input = screen.getByRole('textbox');
    await user.type(input, '插一句{Enter}');
    expect(chat.send).toHaveBeenCalledWith('插一句');
    expect(input).toHaveValue('');
  });

  it('发送请求尚未结束时清空输入，执行中显示停止按钮', async () => {
    const user = userEvent.setup();
    let finishSend: (accepted: boolean) => void = () => undefined;
    const send = vi.fn(
      () =>
        new Promise<boolean>((resolve) => {
          finishSend = resolve;
        }),
    );
    const chat = createChat({ send });
    const { rerender } = renderWithProviders(
      <AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />,
    );
    await screen.findByRole('textbox');
    const input = screen.getByRole('textbox');
    await user.type(input, '问一句{Enter}');
    expect(send).toHaveBeenCalledWith('问一句');
    expect(input).toHaveValue('');

    rerender(
      <AgentPage
        chat={{ ...chat, running: true }}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );
    expect(screen.getByRole('button', { name: '取消' })).toBeEnabled();
    expect(input).toHaveValue('');
    finishSend(true);
  });

  it('外层折叠收起工具调用之前的过程正文，保留最后的答复', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '读一下项目', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 't1',
              kind: 'text',
              text: '我会先读取工作区的目录结构和关键文件。',
              startedAt: 0,
              endedAt: 500,
            },
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 500,
              endedAt: 1000,
              callId: 'c1',
              name: 'list_dir',
              arguments: '{}',
              output: 'README.md',
              toolStatus: 'success',
            },
            {
              id: 't2',
              kind: 'text',
              text: '项目概览：ai-profile',
              startedAt: 1000,
              endedAt: 4000,
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 4000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);

    expect(screen.queryByText('我会先读取工作区的目录结构和关键文件。')).not.toBeInTheDocument();
    expect(screen.queryByText('读取目录')).not.toBeInTheDocument();
    expect(screen.getByText('项目概览：ai-profile')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '已完成 4秒' }));
    expect(screen.getByText('我会先读取工作区的目录结构和关键文件。')).toBeInTheDocument();
    expect(screen.getByText('读取目录')).toBeInTheDocument();
    expect(screen.getByText('项目概览：ai-profile')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '已完成 4秒' }));
    expect(screen.queryByText('我会先读取工作区的目录结构和关键文件。')).not.toBeInTheDocument();
    expect(screen.queryByText('读取目录')).not.toBeInTheDocument();
    expect(screen.getByText('项目概览：ai-profile')).toBeInTheDocument();
  });

  it('工具调用卡片展示中文工具名、参数、结果和耗时，不显示状态图标，折叠后正文仍展示', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '看看代码', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 1000,
              endedAt: 4000,
              callId: 'c1',
              name: 'read_file',
              arguments: '{"path":"src/main.rs"}',
              output: '     1|fn main() {}',
              toolStatus: 'success',
            },
            {
              id: 'tool2',
              kind: 'tool',
              text: '',
              startedAt: 1000,
              endedAt: 1200,
              callId: 'c2',
              name: 'grep',
              arguments: '{"pattern":"("}',
              workspaceRoot: 'D:\\work\\zero-one',
              output: '正则表达式无效',
              toolStatus: 'error',
            },
            { id: 't1', kind: 'text', text: '代码结论', startedAt: 1500, endedAt: 2000 },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 2000,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    // jsdom 里指针坐标会落到工作区选择上，这里只切换折叠，避免带出选择框清除按钮
    fireEvent.click(screen.getByRole('button', { name: '已完成 2秒' }));

    expect(screen.getByText('读取文件')).toBeInTheDocument();
    expect(screen.getByText('搜索内容')).not.toHaveClass('ant-typography-danger');
    expect(screen.getByText('读取文件')).not.toHaveClass('ant-typography-danger');
    expect(screen.queryByText('read_file')).not.toBeInTheDocument();
    expect(screen.queryByText(/（失败）/)).not.toBeInTheDocument();
    expect(screen.queryByText(/执行失败/)).not.toBeInTheDocument();
    expect(screen.queryByText(/执行完成/)).not.toBeInTheDocument();
    expect(screen.getByText('3').closest(`.${durationTextStyles.duration}`)).toHaveClass(
      'ant-flex',
    );
    expect(screen.getByText('3').closest(`.${durationTextStyles.duration}`)).toHaveTextContent(
      '3秒',
    );
    expect(screen.getByText('3').closest('[class*="thought-chain-node-title"]')).toHaveTextContent(
      '读取文件',
    );
    expect(screen.getByText('200').closest(`.${durationTextStyles.duration}`)).toHaveClass(
      'ant-flex',
    );
    expect(screen.getByText('200').closest(`.${durationTextStyles.duration}`)).toHaveTextContent(
      '200毫秒',
    );
    const failedDescription = screen
      .getByText('搜索内容')
      .closest('.ant-thought-chain-node')
      ?.querySelector('.ant-thought-chain-node-description');
    expect(failedDescription).toHaveTextContent('在 D:\\work\\zero-one 中搜索 (失败。');
    expect(document.querySelector('[class*="thought-chain-node-icon"]')).toBeNull();
    expect(document.querySelector('.anticon-close-circle')).toBeNull();
    expect(document.querySelector('.anticon-check-circle')).toBeNull();
    expect(document.querySelector('[class*="motion-blink"]')).toBeNull();

    await screen.findByRole('textbox');
    await user.click(screen.getByText('搜索内容'));
    const output = await screen.findByText(/正则表达式无效/);
    expect(output.closest('.ant-card')).toBeNull();
    const expandIcon = screen
      .getByText('搜索内容')
      .closest('[class*="thought-chain-node-title"]')
      ?.querySelector('[class*="collapse-icon"]');
    expect(expandIcon).not.toBeNull();
    const result = output.closest(`.${textResultStyles.body}`);
    expect(result).not.toBeNull();
    expect(result).not.toHaveTextContent('在 D:\\work\\zero-one 中搜索 (失败。');
    expect(result).toHaveTextContent('正则表达式无效');
    expect(result?.textContent).not.toContain('"pattern"');

    await user.click(screen.getByRole('button', { name: '已完成 2秒' }));
    expect(screen.queryByText('读取文件')).not.toBeInTheDocument();
    expect(screen.getByText('代码结论')).toBeInTheDocument();
  });

  it('写入和编辑工具使用中文名称与自然语言描述，不展示原始参数', () => {
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '改一下文件', streaming: false },
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 1500,
              callId: 'c1',
              name: 'write_file',
              arguments: JSON.stringify({ path: 'src/main.ts', content: 'const value = 1;\n' }),
              workspaceRoot: 'D:\\work\\zero-one',
              output: '已写入 src/main.ts（+1 -0 行）',
              toolStatus: 'success',
            },
            {
              id: 'tool2',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 200,
              callId: 'c2',
              name: 'edit_file',
              arguments: JSON.stringify({
                path: 'src/main.ts',
                old_text: 'const value = 1;',
                new_text: 'const value = 2;',
              }),
              workspaceRoot: 'D:\\work\\zero-one',
              output: '已写入 src/main.ts（+1 -1 行）',
              toolStatus: 'success',
            },
            {
              id: 'tool3',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 100,
              callId: 'c3',
              name: 'submit_plan',
              arguments: JSON.stringify({
                title: '修复登录',
                summary: '调整表单校验并补充测试',
              }),
              output: '计划标题、摘要和正文提交状态已更新',
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 200,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);

    const writeNode = screen.getByText('写入文件').closest('.ant-thought-chain-node');
    expect(writeNode?.querySelector('.ant-thought-chain-node-description')).toHaveTextContent(
      '写入 D:\\work\\zero-one\\src\\main.ts 文件，共 1 行。',
    );
    const editNode = screen.getByText('编辑文件').closest('.ant-thought-chain-node');
    expect(editNode?.querySelector('.ant-thought-chain-node-description')).toHaveTextContent(
      '编辑 D:\\work\\zero-one\\src\\main.ts 文件，新增 1 行、删除 1 行。',
    );
    const planNode = screen.getByText('提交计划').closest('.ant-thought-chain-node');
    expect(planNode?.querySelector('.ant-thought-chain-node-description')).toHaveTextContent(
      '「修复登录」已提交。',
    );
    expect(screen.queryByText('write_file')).not.toBeInTheDocument();
    expect(screen.queryByText('edit_file')).not.toBeInTheDocument();
    expect(screen.queryByText('submit_plan')).not.toBeInTheDocument();
    expect(screen.queryByText(/content:/)).not.toBeInTheDocument();
  });

  it('思考进行中用标题闪动表示，结束后停止闪动', () => {
    const reasoning = {
      id: 'r1',
      kind: 'reasoning' as const,
      text: '先想一下',
      startedAt: 0,
      endedAt: null,
    };
    const { rerender } = renderWithProviders(
      <AgentPage
        chat={createChat({
          messages: [
            {
              id: '2',
              role: 'assistant',
              parts: [reasoning],
              streaming: true,
              startedAt: 0,
              endedAt: null,
            },
          ],
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );

    expect(screen.queryByText('思考中')).not.toBeInTheDocument();
    expect(document.querySelector('.ant-think-status-text')).toHaveTextContent(
      /^思考了 [\d.]+(毫秒|秒|分钟|小时)$/,
    );
    expect(document.querySelector('.ant-think-status-text')?.className).toContain('motion-blink');

    rerender(
      <AgentPage
        chat={createChat({
          messages: [
            {
              id: '2',
              role: 'assistant',
              parts: [
                { ...reasoning, endedAt: 1000 },
                { id: 't1', kind: 'text', text: '答复', startedAt: 1000, endedAt: 2000 },
              ],
              streaming: false,
              startedAt: 0,
              endedAt: 2000,
            },
          ],
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );

    expect(document.querySelector('.ant-think-status-text')).toHaveTextContent('思考了 1秒');
    expect(document.querySelector('.ant-think-status-text')?.className).not.toContain(
      'motion-blink',
    );
  });

  it('工具执行中用标题闪动表示，不显示状态图标和执行中文字', () => {
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: null,
              callId: 'c1',
              name: 'list_dir',
              arguments: '{}',
              toolStatus: 'loading',
            },
          ],
          streaming: true,
          startedAt: 0,
          endedAt: null,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);

    const title = screen.getByText('读取目录');
    expect(title.closest('[class*="motion-blink"]')).not.toBeNull();
    expect(screen.queryByText(/执行中/)).not.toBeInTheDocument();
    expect(document.querySelector('[class*="thought-chain-node-icon"]')).toBeNull();
    expect(document.querySelector('.anticon-loading')).toBeNull();
  });

  it('读取目录和查找文件的卡片显示中文名称', () => {
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 10,
              callId: 'c1',
              name: 'list_dir',
              arguments: '{"path":"D:\\\\work\\\\zero-one"}',
              output: 'src/',
              toolStatus: 'success',
            },
            {
              id: 'tool2',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 10,
              callId: 'c2',
              name: 'glob',
              arguments: '{}',
              output: 'src/main.rs',
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 10,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(screen.getByText('读取目录')).toBeInTheDocument();
    expect(screen.getByText('查找文件')).toBeInTheDocument();
  });

  it('读取目录的展开内容按 Markdown 写法显示说明和列表，路径保留单个反斜杠', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 37,
              callId: 'c1',
              name: 'list_dir',
              arguments: '{"path":"D:\\\\work\\\\zero-one"}',
              workspaceRoot: 'D:\\work\\zero-one',
              output: '.claude/\n.cursor/',
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 37,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');
    await user.click(screen.getByText('读取目录'));
    const summary = await screen.findByText(
      combinedTextMatcher('读取 D:\\work\\zero-one 目录，共 2 个结果。'),
    );
    expect(summary).toBeInTheDocument();
    expect(summary).toHaveClass(toolTextStyles.text);
    openPath.mockResolvedValue(undefined);
    const link = screen.getByRole('link', { name: 'D:\\work\\zero-one' });
    expect(link).not.toHaveAttribute('title');
    await user.click(link);
    expect(openPath).toHaveBeenCalledWith('D:\\work\\zero-one', 'D:\\work\\zero-one');
    const first = screen.getByText('.claude/');
    const second = screen.getByText('.cursor/');
    expect(screen.queryByText('- .claude/')).not.toBeInTheDocument();
    const row = first.closest('.ant-listy-item');
    expect(row?.getAttribute('style')).toContain('padding-block: var(--app-padding-xxs)');
    expect(row?.getAttribute('style')).toContain('line-height: var(--app-line-height-sm)');
    expect(first.closest('.ant-listy')).not.toBeNull();
    expect(second.closest('.ant-listy')).not.toBeNull();
    expect(summary.closest('.ant-card')).toBeNull();
    expect(summary.closest('[class*="thought-chain-node-description"]')).not.toBeNull();
    const card = first.closest('.ant-card');
    expect(card?.getAttribute('style')).toContain('width: 100%');
    expect(card?.closest('.ant-thought-chain')?.getAttribute('style')).toContain('width: 100%');
    expect(card?.closest('.ant-thought-chain-node')?.getAttribute('style')).toContain(
      'width: 100%',
    );
    expect(first.closest('.ant-listy')?.getAttribute('style')).toContain('width: 100%');
  });

  it('读取计划文件时去掉扩展前缀并可通过系统默认程序打开', async () => {
    const user = userEvent.setup();
    const extended = '\\\\?\\C:\\Users\\Administrator\\.zeroone\\plans\\w1\\p1.md';
    const expected = 'C:\\Users\\Administrator\\.zeroone\\plans\\w1\\p1.md';
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 12,
              callId: 'c1',
              name: 'read_file',
              arguments: JSON.stringify({ path: extended }),
              workspaceRoot: 'D:\\work\\zero-one',
              output: '     1|# 计划',
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 12,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');
    await user.click(screen.getByText('读取文件'));
    const link = await screen.findByRole('link', { name: expected });
    expect(link).not.toHaveAttribute('title');
    await user.hover(link);
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    expect(screen.queryByText(/\\\\\?\\/)).not.toBeInTheDocument();
    openPath.mockResolvedValue(undefined);
    await user.click(link);
    expect(openPath).toHaveBeenCalledWith(expected, 'D:\\work\\zero-one');
  });

  it('目录结果较多时展开只渲染可视区域附近的条目', async () => {
    const user = userEvent.setup();
    const output = Array.from({ length: 661 }, (_, index) => `result-${index}.txt`).join('\n');
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 90,
              callId: 'c1',
              name: 'list_dir',
              arguments: '{"path":"D:\\\\work\\\\hr-mentor-web"}',
              workspaceRoot: 'D:\\work\\hr-mentor-web',
              output,
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 90,
        },
      ],
    });
    const { container } = renderWithProviders(
      <AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />,
    );
    await screen.findByRole('textbox');
    await user.click(screen.getByText('读取目录'));

    expect(
      await screen.findByText(
        combinedTextMatcher('读取 D:\\work\\hr-mentor-web 目录，共 661 个结果。'),
      ),
    ).toBeInTheDocument();
    expect(await screen.findByText('result-0.txt')).toBeInTheDocument();

    const renderedRows = container.querySelectorAll('.ant-listy-item');
    expect(renderedRows.length).toBeGreaterThan(0);
    expect(renderedRows.length).toBeLessThan(661);
    expect(screen.queryByText('result-660.txt')).not.toBeInTheDocument();
    expect(
      renderedRows[renderedRows.length - 1]?.querySelector(`.${pathResultStyles.last}`),
    ).toBeNull();

    const holder = container.querySelector('.ant-listy-holder');
    expect(holder?.getAttribute('style')).toContain('max-height: 201px');
    expect(holder?.closest('.ant-card-body')?.getAttribute('style') ?? '').toContain('padding: 0');
  });

  it('未指定目录时显示这次工具调用的工作区路径，相对路径也按该路径展开，不跟随当前选中的工作区', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 10,
              callId: 'c1',
              name: 'list_dir',
              arguments: '{}',
              workspaceRoot: 'D:\\work\\zero-one',
              output: '.claude/',
              toolStatus: 'success',
            },
            {
              id: 'tool2',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 10,
              callId: 'c2',
              name: 'list_dir',
              arguments: '{"path":"src"}',
              workspaceRoot: 'D:\\work\\zero-one',
              output: 'src/main.rs',
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 10,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');
    const titles = screen.getAllByText('读取目录');
    await user.click(titles[0]);
    await user.click(titles[1]);
    expect(
      await screen.findByText(combinedTextMatcher('读取 D:\\work\\zero-one 目录，共 1 个结果。')),
    ).toBeInTheDocument();
    expect(
      screen.getByText(combinedTextMatcher('读取 D:\\work\\zero-one\\src 目录，共 1 个结果。')),
    ).toBeInTheDocument();
    openPath.mockResolvedValue(undefined);
    const pathLink = screen.getByRole('link', { name: '.claude/' });
    expect(pathLink).not.toHaveClass('ant-typography-ellipsis');
    await user.click(pathLink);
    expect(openPath).toHaveBeenCalledWith('D:\\work\\zero-one\\.claude', 'D:\\work\\zero-one');
    await user.click(screen.getByRole('link', { name: 'src/main.rs' }));
    expect(openPath).toHaveBeenCalledWith('D:\\work\\zero-one\\src\\main.rs', 'D:\\work\\zero-one');
    expect(screen.queryByText(/C:\\app\\workspaces\\chat 目录/)).not.toBeInTheDocument();
    expect(screen.queryByText(/工作区根目录/)).not.toBeInTheDocument();
  });

  it('搜索内容和查找文件的模式用代码样式与普通文字区分', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 157,
              callId: 'c1',
              name: 'grep',
              arguments: '{"pattern":"工作经历|工作年限|履历|任职|就职","case_insensitive":true}',
              workspaceRoot: 'D:\\work\\resume-ai-chat',
              output: '没有找到匹配 工作经历|工作年限|履历|任职|就职 的内容',
              toolStatus: 'success',
            },
            {
              id: 'tool2',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 50,
              callId: 'c2',
              name: 'glob',
              arguments: '{"pattern":"**/*"}',
              workspaceRoot: 'D:\\work\\resume-ai-chat',
              output: 'public/preview.gif\napp/page.tsx',
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 157,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');
    await user.click(screen.getByText('查找文件'));

    const grepPatterns = await screen.findAllByText('工作经历|工作年限|履历|任职|就职');
    expect(grepPatterns).toHaveLength(1);
    for (const pattern of grepPatterns) {
      expect(pattern.tagName).toBe('CODE');
      expect(pattern.closest('.ant-typography')).not.toBeNull();
    }
    const globPattern = screen.getByText('**/*');
    expect(globPattern.tagName).toBe('CODE');
    expect(globPattern.closest(`.${toolTextStyles.text}`)).toHaveTextContent(
      '在 D:\\work\\resume-ai-chat 中按文件名模式 **/* 查找文件，共 2 个结果。',
    );
    expect(grepPatterns[0].closest(`.${toolTextStyles.text}`)).toHaveTextContent(
      '在 D:\\work\\resume-ai-chat 中搜索 工作经历|工作年限|履历|任职|就职，忽略大小写，共 0 个结果。',
    );
  });

  it('搜索内容成功后按文件分组展示，不进入通用路径列表', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'tool1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 324,
              callId: 'c1',
              name: 'grep',
              arguments: '{"pattern":"章节|顺序","path":"docs"}',
              workspaceRoot: 'D:\\work\\zero-one',
              output:
                'docs/guide.md:83:| A. 解析 | 章节顺序 |\ndocs/guide.md:126:产出统一结构\ndocs/guide.md:146:顺序说明',
              toolStatus: 'success',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 324,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');
    const description = screen
      .getByText('搜索内容')
      .closest('.ant-thought-chain-node')
      ?.querySelector('.ant-thought-chain-node-description');
    expect(description).toHaveTextContent(
      '在 D:\\work\\zero-one\\docs 中搜索 章节|顺序，共 3 个结果，涉及 1 个文件。',
    );
    await user.click(screen.getByText('搜索内容'));

    const link = await screen.findByRole('link', { name: 'docs/guide.md' });
    expect(link).not.toHaveAttribute('title');
    await user.hover(link);
    expect(screen.queryByRole('tooltip')).not.toBeInTheDocument();
    expect(screen.getByText('3 处')).toBeInTheDocument();
    expect(screen.getByText('83')).toBeInTheDocument();
    expect(document.querySelector('.ant-listy-group-header')).not.toBeNull();
  });

  it('插话分隔线始终标明插话，取消后也不改文案', () => {
    const chat = createChat({
      messages: [
        { id: '1', role: 'user', content: '你好', streaming: false },
        {
          id: 's1',
          role: 'system',
          steerId: 's1',
          content: '补充要求',
          status: 'queued',
          streaming: false,
        },
        {
          id: 's2',
          role: 'system',
          steerId: 's2',
          content: '取消前的插话',
          status: 'discarded',
          streaming: false,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    const labels = screen.getAllByText('插话');
    expect(labels).toHaveLength(2);
    expect(screen.getByText('补充要求')).toBeInTheDocument();
    expect(screen.queryByText('未生效')).not.toBeInTheDocument();
    expect(screen.getByText('取消前的插话')).toBeInTheDocument();
    expect(labels[0].closest('.ant-divider')).toHaveClass('ant-divider-plain');
    expect(labels[1].closest('.ant-divider')).toHaveClass('ant-divider-plain');
    expect(screen.getByText('补充要求').closest('.ant-bubble')).toHaveClass('ant-bubble-end');
    expect(screen.getByText('取消前的插话').closest('.ant-bubble')).toHaveClass('ant-bubble-end');
  });

  it('等待审批时的系统提示使用 Bubble.System 默认外观', () => {
    const chat = createChat({
      messages: [
        {
          id: 's1',
          role: 'system',
          steerId: 's1',
          content: '先停一下',
          status: 'queued',
          waitingApproval: true,
          streaming: false,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    const hint = screen.getByText('等待审批，审批处理后交给智能助手');
    expect(hint.closest('.ant-bubble')).toHaveClass('ant-bubble-system');
    expect(hint.closest('.ant-bubble-content')).toHaveClass('ant-bubble-content-shadow');
    expect(screen.getByText('先停一下').closest('.ant-bubble')).toHaveClass('ant-bubble-end');
    expect(screen.queryByText('插话')).not.toBeInTheDocument();
  });

  it('等待审批时取消后不再提示消息未交给智能助手', () => {
    const chat = createChat({
      messages: [
        {
          id: 's1',
          role: 'system',
          steerId: 's1',
          content: '先停一下',
          status: 'discarded',
          waitingApproval: true,
          streaming: false,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(screen.getByText('先停一下')).toBeInTheDocument();
    expect(screen.queryByText('等待审批，审批处理后交给智能助手')).not.toBeInTheDocument();
    expect(screen.queryByText('未交给智能助手')).not.toBeInTheDocument();
    expect(screen.queryByText('插话')).not.toBeInTheDocument();
  });

  it('审批等待中的两条插话注入后，后续回复显示在这两条消息下方', () => {
    const chat = createChat({
      messages: [
        {
          id: 'a1',
          role: 'assistant',
          streaming: false,
          startedAt: 0,
          endedAt: 1000,
          parts: [
            {
              id: 't1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 1000,
              callId: 'c1',
              name: 'run_shell',
              arguments: '{"command":"Get-Location"}',
              workspaceRoot: 'C:\\work',
              output: 'Path',
              toolStatus: 'success',
              approvalStatus: 'allowed',
            },
          ],
        },
        {
          id: 's1',
          role: 'system',
          steerId: 's1',
          content: '先停一下，等我决定',
          status: 'injected',
          waitingApproval: true,
          streaming: false,
        },
        {
          id: 's2',
          role: 'system',
          steerId: 's2',
          content: '先停一下，等我决定',
          status: 'injected',
          waitingApproval: true,
          streaming: false,
        },
        {
          id: 'a2',
          role: 'assistant',
          streaming: false,
          startedAt: 1000,
          endedAt: 2000,
          parts: [
            { id: 'p1', kind: 'text', text: '已停下，等你决定。', startedAt: 1000, endedAt: 2000 },
          ],
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(screen.getAllByText('先停一下，等我决定')).toHaveLength(2);
    expect(screen.getByText('已停下，等你决定。')).toBeInTheDocument();
    expect(screen.queryByText('等待审批，审批处理后交给智能助手')).not.toBeInTheDocument();
  });

  it('中断的历史轮次标题显示已中断', () => {
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [
            {
              id: 'q1',
              kind: 'tool',
              text: '',
              startedAt: 0,
              endedAt: 0,
              callId: 'q1',
              name: 'ask_question',
              toolStatus: 'error',
              output: '本轮已中断，未执行该工具',
            },
          ],
          streaming: false,
          startedAt: 0,
          endedAt: 0,
          interrupted: true,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(findTurnTitle('已中断 0毫秒')).toBeInTheDocument();
    expect(screen.queryByText('已完成')).not.toBeInTheDocument();
  });

  it('助手消息达到轮数上限时标明已达上限', () => {
    const chat = createChat({
      messages: [
        {
          id: '2',
          role: 'assistant',
          parts: [{ id: 't1', kind: 'text', text: '已有内容', startedAt: 0, endedAt: 1000 }],
          streaming: false,
          startedAt: 0,
          endedAt: 1000,
          limitReached: true,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    expect(screen.getByText('已达上限')).toBeInTheDocument();
  });

  it('计划卡可由隐藏按钮和计划标签切换显隐，标签栏在有计划时始终保留', async () => {
    const user = userEvent.setup();
    const chat = createChat({
      plans: [
        {
          id: 'p1',
          workspaceId: 'chat',
          title: '修复同步',
          summary: '按步骤处理',
          status: 'pending',
          bodyAvailable: true,
          bodyPath: 'C:\\data\\plans\\p1.md',
          progress: null,
        },
      ],
    });
    renderWithProviders(<AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />);
    await screen.findByRole('textbox');

    expect(screen.getByText('修复同步')).toBeInTheDocument();
    const tab = screen.getByRole('button', { name: '计划' });
    expect(tab).toHaveAttribute('aria-pressed', 'true');

    await user.click(screen.getByRole('button', { name: '隐藏计划' }));
    expect(screen.queryByRole('button', { name: '隐藏计划' })).not.toBeInTheDocument();
    expect(screen.queryByText('修复同步')).not.toBeInTheDocument();
    const hiddenTab = screen.getByRole('button', { name: '计划' });
    expect(hiddenTab).toHaveAttribute('aria-pressed', 'false');

    await user.click(hiddenTab);
    expect(screen.getByText('修复同步')).toBeInTheDocument();
    const visibleTab = screen.getByRole('button', { name: '计划' });
    expect(visibleTab).toHaveAttribute('aria-pressed', 'true');

    await user.click(visibleTab);
    expect(screen.queryByText('修复同步')).not.toBeInTheDocument();
  });

  it('没有当前计划时不显示计划标签栏和计划卡', async () => {
    renderWithProviders(
      <AgentPage chat={createChat()} workspace={defaultWorkspace} unavailable={false} />,
    );
    await screen.findByRole('textbox');
    expect(screen.queryByRole('button', { name: '计划' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '隐藏计划' })).not.toBeInTheDocument();
  });

  it('计划已撤销时隐藏计划标签栏和计划卡', async () => {
    renderWithProviders(
      <AgentPage
        chat={createChat({
          plans: [
            {
              id: 'p1',
              workspaceId: 'chat',
              title: '修复同步',
              summary: '按步骤处理',
              status: 'discarded',
              bodyAvailable: true,
              bodyPath: 'C:\\data\\plans\\p1.md',
              progress: null,
            },
          ],
        })}
        workspace={defaultWorkspace}
        unavailable={false}
      />,
    );
    await screen.findByRole('textbox');
    expect(screen.queryByRole('button', { name: '计划' })).not.toBeInTheDocument();
    expect(screen.queryByText('修复同步')).not.toBeInTheDocument();
  });

  describe('流式输出时的渲染', () => {
    function ChatHarness() {
      const chat = useAgentChat();
      const { selectWorkspace, workspaceId } = chat;
      useEffect(() => {
        if (workspaceId !== 'chat') selectWorkspace('chat');
      }, [selectWorkspace, workspaceId]);
      return <AgentPage chat={chat} workspace={defaultWorkspace} unavailable={false} />;
    }

    const sessions: { id: string; emit: (event: AgentEventDto) => void; finish: () => void }[] = [];

    beforeEach(async () => {
      sessions.length = 0;
      await setProvidersSettings({
        items: [
          {
            id: 'deepseek',
            models: [
              {
                id: 'deepseek-flash',
                displayName: 'Flash',
                contextWindow: 128000,
                maxOutputTokens: 8192,
                inputTypes: ['text'],
                reasoningEnabled: true,
                reasoningLevels: [
                  { tier: 'low', apiValue: 'low' },
                  { tier: 'high', apiValue: 'high' },
                ],
              },
            ],
          },
        ],
      });
      subscribeAgent.mockImplementation(
        async (sessionId: string, onEvent: (event: AgentEventDto) => void) => {
          sessions.push({ id: sessionId, emit: onEvent, finish: () => undefined });
        },
      );
      startAgent.mockImplementation(async () => ({
        turnId: startAgent.mock.calls.length,
      }));
    });

    afterEach(async () => {
      await act(async () => {
        sessions.forEach((session) => session.finish());
        await setProvidersSettings({ items: [] });
      });
    });

    function emit(session: (typeof sessions)[number], event: Record<string, unknown>) {
      act(() => {
        session.emit({
          sessionId: session.id,
          agentId: 'main',
          parentAgentId: null,
          ...event,
        } as AgentEventDto);
      });
    }

    async function sendMessage(user: ReturnType<typeof userEvent.setup>, text: string) {
      const input = screen.getByRole('textbox');
      await waitFor(() => expect(input).toBeEnabled());
      await user.click(input);
      await user.type(input, `${text}{Enter}`);
    }

    function countHistoricalRenders() {
      return processPartCalls.filter((parts) => parts.some((part) => part.text === '历史回答'))
        .length;
    }

    function countToolRenders(path: string) {
      return toolContentCalls.filter((input) => input.arguments?.includes(path)).length;
    }

    it('流式更新当前回复时，历史助手内容、未变化的工具卡片和输入区不重新渲染', async () => {
      const user = userEvent.setup();
      renderWithProviders(<ChatHarness />);
      await screen.findByRole('textbox');
      await screen.findByText('Flash / high');

      await sendMessage(user, '第一问');
      await waitFor(() => expect(sessions.length).toBeGreaterThan(0));
      const first = sessions[sessions.length - 1]!;
      emit(first, { kind: 'textDelta', turnId: 1, text: '历史回答' });
      emit(first, { kind: 'turnFinished', turnId: 1, cancelled: false });
      await screen.findByText('历史回答');

      await sendMessage(user, '第二问');
      await waitFor(() => expect(startAgent).toHaveBeenCalledTimes(2));
      const second = first;
      emit(second, {
        kind: 'toolStarted',
        turnId: 2,
        callId: 'tool-current',
        name: 'read_file',
        arguments: '{"path":"current-tool.md"}',
        workspaceRoot: 'C:\\app\\workspaces\\chat',
      });
      emit(second, {
        kind: 'toolFinished',
        turnId: 2,
        callId: 'tool-current',
        output: '工具结果',
        isError: false,
        meta: null,
      });
      emit(second, { kind: 'textDelta', turnId: 2, text: '当前回答' });
      await screen.findByText('当前回答');
      await screen.findByRole('button', { name: '取消' });

      const historicalBefore = countHistoricalRenders();
      const toolBefore = countToolRenders('current-tool.md');
      const senderBefore = senderRenders.count;
      expect(historicalBefore).toBeGreaterThan(0);
      expect(toolBefore).toBeGreaterThan(0);

      emit(second, { kind: 'textDelta', turnId: 2, text: '继续' });
      emit(second, { kind: 'textDelta', turnId: 2, text: '输出' });
      await screen.findByText('当前回答继续输出');

      expect(countHistoricalRenders()).toBe(historicalBefore);
      expect(countToolRenders('current-tool.md')).toBe(toolBefore);
      expect(senderRenders.count).toBe(senderBefore);
    });

    it('流式正文保留逐字显示使用的布尔流式配置', async () => {
      const user = userEvent.setup();
      renderWithProviders(<ChatHarness />);
      await screen.findByRole('textbox');
      await screen.findByText('Flash / high');

      await sendMessage(user, '问一句');
      await waitFor(() => expect(sessions.length).toBeGreaterThan(0));
      emit(sessions[sessions.length - 1]!, { kind: 'textDelta', turnId: 1, text: '逐字正文' });
      await screen.findByText('逐字正文');

      const active = markdownStreaming.filter((item) => item.content === '逐字正文');
      expect(active.length).toBeGreaterThan(0);
      expect(active.every((item) => item.streaming === true)).toBe(true);
    });

    it('模型选择变化后输入区仍更新所选档位', async () => {
      const user = userEvent.setup();
      renderWithProviders(<ChatHarness />);
      await screen.findByRole('textbox');
      await screen.findByText('Flash / high');

      await user.click(modelCombobox());
      await user.click(await screen.findByText('Flash'));
      await user.click(await screen.findByText('low'));
      await screen.findByText('Flash / low');
    });
  });
});
