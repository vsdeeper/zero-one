import { act, fireEvent, render, waitFor } from '@testing-library/react';
import { renderWithProviders } from '@tests/render';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ChatPart } from '../../../../../../../../types';
import { SCROLLBAR_HIDE_DELAY_MS } from '../../../../constants';
import { formatToolContent, hasToolResultDetails } from '../../utils';
import ToolDetail from './ToolDetail';
import fileRenderStyles from '../../../FileRender/FileRender.module.css';
import pathResultStyles from './components/PathResult/PathResult.module.css';
import textResultStyles from './components/TextResult/TextResult.module.css';

function shadowText(element: Element | null | undefined): string {
  return element?.shadowRoot?.textContent ?? '';
}

function lineNumbers(element: Element | null | undefined): string[] {
  return Array.from(element?.shadowRoot?.querySelectorAll('[data-line-number-content]') ?? []).map(
    (node) => node.textContent ?? '',
  );
}

function content(input: { name: string; arguments: string; output: string; failed?: boolean }) {
  return formatToolContent({
    name: input.name,
    arguments: input.arguments,
    output: input.output,
    failed: input.failed ?? false,
    running: false,
    workspaceRoot: 'D:\\work\\zero-one',
  });
}

const onApprove = async () => undefined;

function toolPart(name: string, workspaceRoot?: string): ChatPart {
  return { id: 'part-1', kind: 'tool', text: '', startedAt: 1, endedAt: 2, name, workspaceRoot };
}

afterEach(() => {
  delete document.documentElement.dataset.theme;
  vi.useRealTimers();
});

describe('ToolDetail', () => {
  it('截断提示只体现在说明里，不作为结果条目', () => {
    const hint = '[结果已截断] 请缩小范围';
    const listed = content({
      name: 'list_dir',
      arguments: '{}',
      output: `main.rs\nlib.rs\n${hint}`,
    });
    expect(listed.items).toHaveLength(2);
    expect(listed.summary.map((segment) => segment.text).join('')).toContain(
      '结果过多，只返回 2 个结果。',
    );

    const searched = content({
      name: 'grep',
      arguments: '{"pattern":"a"}',
      output: `main.rs:1:a\n${hint}`,
    });
    expect(searched.grep?.unparsed).toEqual([]);
    expect(searched.summary.map((segment) => segment.text).join('')).toContain(
      '结果过多，只返回前 1 个结果，涉及 1 个文件。',
    );
  });

  it('路径类结果用 Listy 逐条展示', () => {
    const { container } = render(
      <ToolDetail
        part={toolPart('list_dir')}
        onApprove={onApprove}
        content={content({
          name: 'list_dir',
          arguments: '{"path":"src"}',
          output: 'main.rs\nlib.rs',
        })}
      />,
    );

    expect(container.querySelector('.ant-listy')).not.toBeNull();
    expect(container.querySelector('.ant-card')).toHaveTextContent('main.rs');
    expect(container.querySelector('.ant-card')).toHaveTextContent('lib.rs');
    expect(container.querySelector('.ant-card-body')?.getAttribute('style') ?? '').toContain(
      'padding: 0',
    );
    const rows = container.querySelectorAll('.ant-listy-item');
    expect(rows[0]?.querySelector(`.${pathResultStyles.last}`)).toBeNull();
    expect(rows[1]?.querySelector(`.${pathResultStyles.last}`)).not.toBeNull();
    expect(container.querySelector('diffs-container')).toBeNull();
  });

  it('按工具名选择结果组件，不根据无关字段猜测', () => {
    const mixed = {
      summary: [],
      items: [[{ text: 'src/main.ts' }]],
      diff: { name: 'src/main.ts', oldContents: 'old', newContents: 'new' },
      text: [{ text: '错误说明' }],
    };
    const { container, rerender } = render(
      <ToolDetail part={toolPart('list_dir')} onApprove={onApprove} content={mixed} />,
    );

    expect(container.querySelector('.ant-listy')).not.toBeNull();
    expect(container.querySelector('diffs-container')).toBeNull();

    rerender(<ToolDetail part={toolPart('unknown_tool')} onApprove={onApprove} content={mixed} />);
    expect(container.querySelector('.ant-listy')).toBeNull();
    expect(container.querySelector('.ant-card')).toBeNull();
    expect(container).toHaveTextContent('错误说明');
  });

  it('工具详情判定只检查当前工具对应的结果字段', () => {
    const grep = content({
      name: 'grep',
      arguments: '{"pattern":"foo"}',
      output: 'src/main.rs:3:foo',
    });
    expect(hasToolResultDetails('grep', grep)).toBe(true);
    expect(hasToolResultDetails('read_file', grep)).toBe(false);
    expect(
      hasToolResultDetails('submit_plan', {
        summary: [],
        items: [[{ text: 'src/main.rs' }]],
      }),
    ).toBe(false);
  });

  it('提交计划说明只写标题，摘要放进展开内容，且摘要已有句末标点时不再追加句号', () => {
    const submitted = content({
      name: 'submit_plan',
      arguments: JSON.stringify({
        title: '更新简历模板',
        summary: '删除教育背景章节并重新生成正式版 PDF。',
      }),
      output: '计划标题、摘要和正文提交状态已更新',
    });

    expect(submitted.summary.map((segment) => segment.text).join('')).toBe(
      '「更新简历模板」已提交。',
    );
    expect(submitted.text?.map((segment) => segment.text).join('')).toBe(
      '删除教育背景章节并重新生成正式版 PDF。',
    );
    expect(hasToolResultDetails('submit_plan', submitted)).toBe(true);
  });

  it('搜索和查找没有匹配结果时不提供展开内容', () => {
    const searched = content({
      name: 'grep',
      arguments: '{"pattern":"foo"}',
      output: '没有找到匹配 foo 的内容',
    });
    expect(searched.summary.map((segment) => segment.text).join('')).toContain('共 0 个结果。');
    expect(searched.text).toBeUndefined();
    expect(hasToolResultDetails('grep', searched)).toBe(false);

    const listed = content({
      name: 'glob',
      arguments: '{"pattern":"*.missing"}',
      output: '没有匹配 *.missing 的文件',
    });
    expect(listed.summary.map((segment) => segment.text).join('')).toContain('共 0 个结果。');
    expect(listed.text).toBeUndefined();
    expect(hasToolResultDetails('glob', listed)).toBe(false);
  });

  it('grep 结果按文件分组并拆分行号、正文和无法解析的行', () => {
    const result = content({
      name: 'grep',
      arguments: '{"pattern":"章节|顺序"}',
      output: [
        'docs/guide.md:83:| 章节 | 顺序 |',
        'docs/guide.md:126:产出统一结构',
        'docs/other.md:1:顺序说明',
        'docs/other.md: [无法搜索: denied]',
      ].join('\n'),
    });

    expect(result.items).toEqual([]);
    expect(result.summary.map((segment) => segment.text).join('')).toBe(
      '在 D:\\work\\zero-one 中搜索 章节|顺序，共 4 个结果，涉及 2 个文件。',
    );
    expect(result.grep).toEqual(
      expect.objectContaining({
        pattern: '章节|顺序',
        caseInsensitive: false,
        unparsed: ['docs/other.md: [无法搜索: denied]'],
        groups: [
          expect.objectContaining({
            path: 'docs/guide.md',
            openPath: 'D:\\work\\zero-one\\docs\\guide.md',
            matches: [
              { line: 83, text: '| 章节 | 顺序 |' },
              { line: 126, text: '产出统一结构' },
            ],
          }),
          expect.objectContaining({
            path: 'docs/other.md',
            openPath: 'D:\\work\\zero-one\\docs\\other.md',
            matches: [{ line: 1, text: '顺序说明' }],
          }),
        ],
      }),
    );

    const { container } = render(
      <ToolDetail
        part={toolPart('grep', 'D:\\work\\zero-one')}
        content={result}
        onApprove={onApprove}
      />,
    );
    expect(container.querySelector('.ant-listy-group-header')).not.toBeNull();
    expect(Array.from(container.querySelectorAll('a')).map((link) => link.textContent)).toEqual([
      'docs/guide.md',
      'docs/other.md',
    ]);
    expect(container.querySelector('mark')).toHaveTextContent('章节');
    expect(container).toHaveTextContent('docs/other.md: [无法搜索: denied]');
  });

  it('文件内容去掉自带行号，按文件格式用 @pierre/diffs 渲染并显示行号', async () => {
    const { container } = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"src/main.rs"}',
          output: '     1|fn main() {}\n     2|',
        })}
      />,
    );

    const block = await waitFor(() => {
      const element = container.querySelector(`diffs-container.${fileRenderStyles.file}`);
      expect(shadowText(element)).toContain('fn main() {}');
      return element;
    });
    expect(shadowText(block)).not.toContain('1|fn main()');
    expect(lineNumbers(block)).toEqual(['1', '2']);
    expect(block?.shadowRoot?.querySelector('[data-disable-line-numbers]')).toBeNull();
    expect(block?.shadowRoot?.querySelector('[data-diffs-header]')).toBeNull();
    expect(container.querySelector('pre')).toBeNull();
    const styleText = Array.from(block?.shadowRoot?.querySelectorAll('style') ?? [])
      .map((style) => style.textContent)
      .join('\n');
    expect(styleText).toContain('overflow: visible');
    expect(styleText).toContain('contain: none');
    const viewport = container.querySelector('.ant-card-body');
    expect(viewport?.className).toContain(fileRenderStyles.body);
    expect(container.querySelector('.ant-card')?.contains(block ?? null)).toBe(true);
  });

  it('读取指定行范围时，行号从该范围的起始行开始', async () => {
    const { container } = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"src/main.rs","start_line":10,"end_line":12}',
          output: '    10|line 10\n    11|line 11\n    12|line 12\n',
        })}
      />,
    );

    await waitFor(() => {
      const element = container.querySelector('diffs-container');
      expect(shadowText(element)).toContain('line 12');
      expect(shadowText(element)).not.toContain('10|line 10');
      expect(lineNumbers(element)).toEqual(['10', '11', '12']);
    });
  });

  it('写入文件展示写入内容和行数，编辑文件展示替换前后的 diff', async () => {
    const written = content({
      name: 'write_file',
      arguments: JSON.stringify({
        path: 'src/main.ts',
        content: 'const value = 1;\nconsole.log(value);\n',
      }),
      output: '已写入 src/main.ts（+2 -0 行）',
    });
    expect(written.summary.map((segment) => segment.text).join('')).toBe(
      '写入 D:\\work\\zero-one\\src\\main.ts 文件，共 2 行。',
    );
    const writeView = render(
      <ToolDetail part={toolPart('write_file')} onApprove={onApprove} content={written} />,
    );
    const writtenBlock = await waitFor(() => {
      const element = writeView.container.querySelector('diffs-container');
      expect(shadowText(element)).toContain('console.log(value);');
      return element;
    });
    expect(lineNumbers(writtenBlock)).toEqual(['1', '2']);
    expect(writtenBlock?.shadowRoot?.querySelector('[data-diff-type]')).toBeNull();
    writeView.unmount();

    const edited = content({
      name: 'edit_file',
      arguments: JSON.stringify({
        path: 'src/main.ts',
        old_text: 'const value = 1;',
        new_text: 'const value = 2;',
      }),
      output: '已写入 src/main.ts（+1 -1 行）',
    });
    expect(edited.summary.map((segment) => segment.text).join('')).toBe(
      '编辑 D:\\work\\zero-one\\src\\main.ts 文件，新增 1 行、删除 1 行。',
    );
    const editView = render(
      <ToolDetail part={toolPart('edit_file')} onApprove={onApprove} content={edited} />,
    );
    await waitFor(() => {
      const element = editView.container.querySelector('diffs-container');
      expect(element?.shadowRoot?.querySelector('pre')?.getAttribute('data-diff-type')).toBe(
        'single',
      );
      expect(element?.shadowRoot?.querySelector('pre')?.getAttribute('data-indicators')).toBe(
        'classic',
      );
      expect(shadowText(element)).not.toContain('No newline at end of file');
      expect(
        element?.shadowRoot?.querySelector('[data-line][data-line-type="change-deletion"]')
          ?.textContent,
      ).toContain('const value = 1;');
      expect(
        element?.shadowRoot?.querySelector('[data-line][data-line-type="change-addition"]')
          ?.textContent,
      ).toContain('const value = 2;');
      expect(element?.shadowRoot?.querySelector('[data-diffs-header]')).toBeNull();
    });
  });

  it('写入或编辑失败时显示错误原因，不展示文件内容或 diff', () => {
    const failed = content({
      name: 'edit_file',
      arguments: JSON.stringify({ path: 'src/main.ts', old_text: 'old', new_text: 'new' }),
      output: 'src/main.ts 中匹配到 2 处相同内容；请补充上下文使其唯一',
      failed: true,
    });
    expect(failed.summary.map((segment) => segment.text).join('')).toBe(
      '编辑 D:\\work\\zero-one\\src\\main.ts 文件失败。',
    );
    const { container, getByText } = render(
      <ToolDetail part={toolPart('edit_file')} onApprove={onApprove} content={failed} />,
    );
    expect(getByText(/匹配到 2 处相同内容/)).toBeInTheDocument();
    expect(getByText(/匹配到 2 处相同内容/).closest('.ant-card')).toBeNull();
    expect(container.querySelector('diffs-container')).toBeNull();
  });

  it('撤销计划只展示操作结果，不展示空参数', () => {
    const revoked = content({
      name: 'discard_plan',
      arguments: '{}',
      output: '当前计划已撤销',
    });
    expect(revoked.summary.map((segment) => segment.text).join('')).toBe(
      '已撤销，计划文档和工作区文件均未改动。',
    );
    expect(revoked.items).toEqual([]);
    expect(revoked.text).toBeUndefined();
  });

  it('开始执行计划只展示操作结果，不展示空参数', () => {
    const started = content({
      name: 'start_plan',
      arguments: '{}',
      output: '计划已开始执行，执行快照已冻结。',
    });
    expect(started.summary.map((segment) => segment.text).join('')).toBe('执行快照已冻结。');
    expect(started.items).toEqual([]);
    expect(started.text).toBeUndefined();
  });

  it('更新待办用中文状态说明待办与进度，未写回磁盘的提示放进展开内容', () => {
    const updated = content({
      name: 'update_plan_step',
      arguments: JSON.stringify({ step: 2, status: 'done' }),
      output: '待办 2「补测试」已标为 done，进度 1 / 2',
    });
    expect(updated.summary.map((segment) => segment.text).join('')).toBe(
      '待办 2「补测试」已标为已完成，进度 1 / 2。',
    );
    expect(updated.text).toBeUndefined();
    expect(hasToolResultDetails('update_plan_step', updated)).toBe(false);

    const unsaved = content({
      name: 'update_plan_step',
      arguments: JSON.stringify({ step: 1, status: 'skipped' }),
      output:
        '待办 1「改文档」已标为 skipped，进度 2 / 2\n计划文件已在外部修改，未写回磁盘；进度只记录在本次执行中',
    });
    expect(unsaved.summary.map((segment) => segment.text).join('')).toBe(
      '待办 1「改文档」已标为已跳过，进度 2 / 2。',
    );
    expect(unsaved.text?.map((segment) => segment.text).join('')).toBe(
      '计划文件已在外部修改，未写回磁盘；进度只记录在本次执行中',
    );

    const failed = content({
      name: 'update_plan_step',
      arguments: JSON.stringify({ step: 3, status: 'done' }),
      output: '待办 3 不存在，共 2 个待办',
      failed: true,
    });
    expect(failed.summary.map((segment) => segment.text).join('')).toBe('更新待办 3 失败。');
    expect(failed.text?.map((segment) => segment.text).join('')).toBe('待办 3 不存在，共 2 个待办');
  });

  it('应用切换为深色时，文件内容使用深色配色', async () => {
    document.documentElement.dataset.theme = 'dark';
    const { container } = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"src/main.rs"}',
          output: '     1|fn main() {}',
        })}
      />,
    );

    await waitFor(() => {
      const element = container.querySelector('diffs-container');
      expect(shadowText(element)).toContain('fn main() {}');
      const styleText = Array.from(element?.shadowRoot?.querySelectorAll('style') ?? [])
        .map((style) => style.textContent)
        .join('\n');
      expect(styleText).toContain('color-scheme: dark');
      expect(styleText).toContain('--diffs-dark-bg: var(--app-color-bg-container)');
    });
  });

  it('切换深浅模式后，指定行范围的行号仍从起始行开始', async () => {
    const { container } = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"src/main.rs","start_line":10,"end_line":12}',
          output: '    10|line 10\n    11|line 11\n    12|line 12\n',
        })}
      />,
    );

    await waitFor(() => {
      const element = container.querySelector('diffs-container');
      expect(lineNumbers(element)).toEqual(['10', '11', '12']);
    });

    document.documentElement.dataset.theme = 'dark';
    await waitFor(() => {
      const element = container.querySelector('diffs-container');
      const styleText = Array.from(element?.shadowRoot?.querySelectorAll('style') ?? [])
        .map((style) => style.textContent)
        .join('\n');
      expect(styleText).toContain('color-scheme: dark');
      expect(lineNumbers(element)).toEqual(['10', '11', '12']);
    });
  });

  it('失败原因和空文件提示按原文展示', () => {
    const failed = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"missing.rs"}',
          output: '无法打开 missing.rs',
          failed: true,
        })}
      />,
    );
    expect(failed.getByText('无法打开 missing.rs')).toBeInTheDocument();
    expect(failed.getByText('无法打开 missing.rs').closest('.ant-card')).toBeNull();
    expect(failed.container.querySelector(`.${textResultStyles.body}`)).not.toBeNull();
    expect(failed.container.querySelector('diffs-container')).toBeNull();
    failed.unmount();

    const empty = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"empty.txt"}',
          output: 'empty.txt 是空文件',
        })}
      />,
    );
    expect(empty.getByText('empty.txt 是空文件')).toBeInTheDocument();
    expect(empty.getByText('empty.txt 是空文件').closest('.ant-card')).toBeNull();
    expect(empty.container.querySelector(`.${textResultStyles.body}`)).not.toBeNull();
    expect(empty.container.querySelector('diffs-container')).toBeNull();
  });

  it('相对路径中的 .. 按真实位置展示，不收进工作区', () => {
    const result = content({
      name: 'read_file',
      arguments: '{"path":"../secret.txt"}',
      output: '路径 ../secret.txt 位于当前工作区之外，已拒绝访问',
      failed: true,
    });
    const summary = result.summary.map((segment) => segment.text).join('');
    expect(summary).toContain('D:\\work\\secret.txt');
    expect(summary).not.toContain('D:\\work\\zero-one\\secret.txt');
    expect(result.summary.find((segment) => segment.openPath)).toBeUndefined();
  });

  it('读取和写入计划文件时去掉扩展前缀并保留可点击目标', () => {
    const extended = '\\\\?\\C:\\Users\\Administrator\\.zeroone\\plans\\w1\\p1.md';
    const expected = 'C:\\Users\\Administrator\\.zeroone\\plans\\w1\\p1.md';
    const cases = [
      {
        name: 'read_file',
        arguments: JSON.stringify({ path: extended }),
        output: '     1|# 计划',
      },
      {
        name: 'write_file',
        arguments: JSON.stringify({ path: extended, content: '# 计划\n' }),
        output: '已写入（+1 -0 行）',
      },
    ];

    for (const item of cases) {
      const result = content(item);
      const summary = result.summary.map((segment) => segment.text).join('');
      expect(summary).toContain(expected);
      expect(summary).not.toContain('\\\\?\\');
      expect(result.summary.find((segment) => segment.text === expected)?.openPath).toBe(expected);
    }
  });

  it('文件和原文滚动或悬停时显示滚动条，停下或离开后延迟收起', async () => {
    const file = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"src/main.rs"}',
          output: '     1|fn main() {}',
        })}
      />,
    );
    const viewport = await waitFor(() => {
      const element = file.container.querySelector('.ant-card-body');
      expect(element).not.toBeNull();
      return element as HTMLElement;
    });
    expect(viewport.className).toContain(fileRenderStyles.body);
    expect(viewport.className).not.toContain(fileRenderStyles.visible);
    vi.useFakeTimers();
    fireEvent.scroll(viewport);
    expect(viewport.className).toContain(fileRenderStyles.visible);
    act(() => {
      vi.advanceTimersByTime(SCROLLBAR_HIDE_DELAY_MS);
    });
    expect(viewport.className).not.toContain(fileRenderStyles.visible);
    fireEvent.mouseEnter(viewport);
    expect(viewport.className).toContain(fileRenderStyles.visible);
    fireEvent.mouseLeave(viewport);
    act(() => {
      vi.advanceTimersByTime(SCROLLBAR_HIDE_DELAY_MS - 1);
    });
    expect(viewport.className).toContain(fileRenderStyles.visible);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(viewport.className).not.toContain(fileRenderStyles.visible);
    file.unmount();

    const text = render(
      <ToolDetail
        part={toolPart('read_file')}
        onApprove={onApprove}
        content={content({
          name: 'read_file',
          arguments: '{"path":"missing.rs"}',
          output: '无法打开 missing.rs',
          failed: true,
        })}
      />,
    );
    const body = text.container.querySelector(`.${textResultStyles.body}`) as HTMLElement;
    expect(body.className).not.toContain(textResultStyles.visible);
    fireEvent.mouseEnter(body);
    expect(body.className).toContain(textResultStyles.visible);
    fireEvent.scroll(body);
    act(() => {
      vi.advanceTimersByTime(SCROLLBAR_HIDE_DELAY_MS);
    });
    expect(body.className).not.toContain(textResultStyles.visible);
  });

  it('执行命令由工具结果区渲染完整的命令卡片', () => {
    const part: ChatPart = {
      id: 'part-1',
      kind: 'tool',
      text: '',
      startedAt: 1,
      endedAt: null,
      callId: 'c1',
      name: 'run_shell',
      workspaceRoot: 'D:\\work\\zero-one',
      toolStatus: 'success',
      approval: {
        kind: 'shell',
        command: 'echo hi',
        timeoutSeconds: 120,
        scripts: [],
        risks: [],
      },
      approvalStatus: 'allowed',
      output: 'hi\n',
    };
    const { container } = render(
      <ToolDetail
        part={part}
        content={content({ name: 'run_shell', arguments: '{"command":"echo hi"}', output: 'hi\n' })}
        onApprove={onApprove}
      />,
    );
    expect(container.querySelector('pre')).toHaveTextContent('hi');
  });

  it('区外审批结束后把工具结果放进审批卡，并用虚线隔开', () => {
    const approval = {
      kind: 'outsideRead' as const,
      path: 'D:\\other\\a.txt',
      scope: 'file' as const,
      validity: '本次运行期间有效',
      risks: [],
    };
    const denied = renderWithProviders(
      <ToolDetail
        part={{
          ...toolPart('read_file'),
          approval,
          approvalStatus: 'denied',
          toolStatus: 'error',
        }}
        content={{ summary: [], items: [], text: [{ text: '用户拒绝了访问' }] }}
        onApprove={onApprove}
      />,
    );
    expect(denied.getByText('已拒绝')).toBeInTheDocument();
    const deniedResult = denied.getByText('用户拒绝了访问');
    expect(deniedResult.closest('.ant-card')).not.toBeNull();
    expect(denied.container.querySelector('.ant-divider-dashed')).not.toBeNull();
    denied.unmount();

    const listed = renderWithProviders(
      <ToolDetail
        part={{
          ...toolPart('list_dir', 'D:\\work\\zero-one'),
          approval: {
            kind: 'outsideRead',
            path: 'C:\\Users\\Administrator\\m4-outside',
            scope: 'directory',
            validity: '本次运行期间有效',
            risks: [],
          },
          approvalStatus: 'allowed',
          toolStatus: 'success',
        }}
        content={content({
          name: 'list_dir',
          arguments: '{"path":"C:\\\\Users\\\\Administrator\\\\m4-outside"}',
          output: 'C:/Users/Administrator/m4-outside/.env',
        })}
        onApprove={onApprove}
      />,
    );
    expect(
      listed.getByText('C:/Users/Administrator/m4-outside/.env').closest('.ant-card'),
    ).toHaveTextContent('C:\\Users\\Administrator\\m4-outside');
    expect(listed.container.querySelectorAll('.ant-card')).toHaveLength(1);
  });

  it('提问只展示题目与作答，不重复展示原始结果', () => {
    const part: ChatPart = {
      ...toolPart('ask_question'),
      toolStatus: 'success',
      questions: [{ question: '用哪个方案？', options: [], multiSelect: false }],
    };
    const view = render(
      <ToolDetail
        part={part}
        content={{ summary: [], items: [], text: [{ text: '原始结果' }] }}
        onApprove={onApprove}
      />,
    );
    expect(view.getByText('用哪个方案？')).toBeInTheDocument();
    expect(view.getByText('未作答')).toBeInTheDocument();
    expect(view.queryByText('原始结果')).toBeNull();
  });

  it('提问等待作答时不展示题目', () => {
    const part: ChatPart = {
      ...toolPart('ask_question'),
      endedAt: null,
      toolStatus: 'loading',
      questions: [{ question: '用哪个方案？', options: [], multiSelect: false }],
    };
    const view = render(
      <ToolDetail
        part={part}
        content={{ summary: [], items: [], text: [{ text: '原始结果' }] }}
        onApprove={onApprove}
      />,
    );
    expect(view.queryByText('用哪个方案？')).toBeNull();
    expect(view.queryByText('等待回答…')).toBeNull();
  });
});
