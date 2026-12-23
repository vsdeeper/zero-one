import { act, fireEvent, render, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { formatToolContent } from '../../utils';
import ToolResult from './ToolResult';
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

afterEach(() => {
  delete document.documentElement.dataset.theme;
  vi.useRealTimers();
});

describe('ToolResult', () => {
  it('路径类结果用 Listy 逐条展示', () => {
    const { container } = render(
      <ToolResult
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

  it('文件内容去掉自带行号，按文件格式用 @pierre/diffs 渲染并显示行号', async () => {
    const { container } = render(
      <ToolResult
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
      <ToolResult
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

  it('应用切换为深色时，文件内容使用深色配色', async () => {
    document.documentElement.dataset.theme = 'dark';
    const { container } = render(
      <ToolResult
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
      <ToolResult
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
      <ToolResult
        content={content({
          name: 'read_file',
          arguments: '{"path":"missing.rs"}',
          output: '无法打开 missing.rs',
          failed: true,
        })}
      />,
    );
    expect(failed.getByText('无法打开 missing.rs').closest('.ant-card')).not.toBeNull();
    expect(failed.container.querySelector(`.${textResultStyles.body}`)).not.toBeNull();
    expect(failed.container.querySelector('diffs-container')).toBeNull();
    failed.unmount();

    const empty = render(
      <ToolResult
        content={content({
          name: 'read_file',
          arguments: '{"path":"empty.txt"}',
          output: 'empty.txt 是空文件',
        })}
      />,
    );
    expect(empty.getByText('empty.txt 是空文件').closest('.ant-card')).not.toBeNull();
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

  it('文件和原文滚动或悬停时显示滚动条，停下或离开后延迟收起', async () => {
    const file = render(
      <ToolResult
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
      vi.advanceTimersByTime(3000);
    });
    expect(viewport.className).not.toContain(fileRenderStyles.visible);
    fireEvent.mouseEnter(viewport);
    expect(viewport.className).toContain(fileRenderStyles.visible);
    fireEvent.mouseLeave(viewport);
    act(() => {
      vi.advanceTimersByTime(2999);
    });
    expect(viewport.className).toContain(fileRenderStyles.visible);
    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(viewport.className).not.toContain(fileRenderStyles.visible);
    file.unmount();

    const text = render(
      <ToolResult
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
      vi.advanceTimersByTime(3000);
    });
    expect(body.className).not.toContain(textResultStyles.visible);
  });
});
