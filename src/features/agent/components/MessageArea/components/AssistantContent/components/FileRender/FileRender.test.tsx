import { XMarkdown } from '@ant-design/x-markdown';
import { render, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import FileRender from './FileRender';
import styles from './FileRender.module.css';
import { normalizeDiffContents } from './utils';

const MARKDOWN_COMPONENTS = { code: FileRender };

function shadowText(element: Element | null | undefined): string {
  return element?.shadowRoot?.textContent ?? '';
}

function lineNumbers(element: Element | null | undefined): string[] {
  return Array.from(element?.shadowRoot?.querySelectorAll('[data-line-number-content]') ?? []).map(
    (node) => node.textContent ?? '',
  );
}

afterEach(() => {
  delete document.documentElement.dataset.theme;
});

describe('FileRender', () => {
  it('保留只有尾换行变化的编辑差异', () => {
    expect(normalizeDiffContents('a', 'a\n')).toEqual(['a', 'a\n']);
    expect(normalizeDiffContents('a\n', 'a')).toEqual(['a\n', 'a']);
    expect(normalizeDiffContents('a', 'b')).toEqual(['a\n', 'b\n']);
    expect(normalizeDiffContents('a\n', 'b\n')).toEqual(['a\n', 'b\n']);
  });

  it('带语言的代码块用 @pierre/diffs 渲染内容和语言标题', async () => {
    const { container } = render(
      <XMarkdown
        content={'```ts\nexport const value = 1;\n```'}
        components={MARKDOWN_COMPONENTS}
      />,
    );

    const block = await waitFor(() => {
      const element = container.querySelector(`diffs-container.${styles.file}`);
      expect(shadowText(element)).toContain('export const value = 1;');
      return element;
    });
    expect(shadowText(block)).toContain('ts');
    expect(block?.shadowRoot?.querySelector('[data-disable-line-numbers]')).toBeNull();
    expect(lineNumbers(block)).toEqual(['1']);
    expect(container.querySelector('[class*="codeHighlighter"]')).toBeNull();
    expect(block?.closest('.ant-card')).not.toBeNull();
    expect(block?.closest('.ant-card-body')?.getAttribute('style') ?? '').not.toContain(
      'max-height',
    );
  });

  it('多行代码块按行显示行号', async () => {
    const { container } = render(
      <XMarkdown
        content={'```ts\nexport const value = 1;\nexport const other = 2;\n```'}
        components={MARKDOWN_COMPONENTS}
      />,
    );

    await waitFor(() => {
      const element = container.querySelector(`diffs-container.${styles.file}`);
      expect(shadowText(element)).toContain('export const other = 2;');
      expect(lineNumbers(element)).toEqual(['1', '2']);
    });
  });

  it('未标注语言的代码块按纯文本显示，不显示标题栏', async () => {
    const { container } = render(
      <XMarkdown content={'```\nplain text\n```'} components={MARKDOWN_COMPONENTS} />,
    );

    const block = await waitFor(() => {
      const element = container.querySelector(`diffs-container.${styles.file}`);
      expect(shadowText(element)).toContain('plain text');
      return element;
    });
    expect(block?.shadowRoot?.querySelector('[data-diffs-header]')).toBeNull();
    expect(block?.shadowRoot?.querySelector('[data-disable-line-numbers]')).toBeNull();
    expect(lineNumbers(block)).toEqual(['1']);
  });

  it('行内代码保持原生 code', () => {
    const { container } = render(
      <XMarkdown content={'行内 `value` 代码'} components={MARKDOWN_COMPONENTS} />,
    );

    const inline = container.querySelector('code');
    expect(inline).toHaveTextContent('value');
    expect(inline?.closest('pre')).toBeNull();
    expect(container.querySelector('diffs-container')).toBeNull();
    expect(container.querySelector('.ant-card')).toBeNull();
  });

  it('应用切换为深色时，代码块使用深色配色并沿用卡片底色', async () => {
    document.documentElement.dataset.theme = 'dark';
    const { container } = render(
      <XMarkdown
        content={'```ts\nexport const value = 1;\n```'}
        components={MARKDOWN_COMPONENTS}
      />,
    );

    await waitFor(() => {
      const element = container.querySelector('diffs-container');
      expect(shadowText(element)).toContain('export const value = 1;');
      const styleText = Array.from(element?.shadowRoot?.querySelectorAll('style') ?? [])
        .map((style) => style.textContent)
        .join('\n');
      expect(styleText).toContain('color-scheme: dark');
      expect(styleText).toContain('--diffs-dark-bg: var(--app-color-bg-container)');
      expect(styleText).toContain('overflow: visible');
      expect(styleText).toContain('contain: none');
      expect(styleText).toContain('padding-block: 0');
      expect(styleText).toContain('padding-top: 0');
      expect(styleText).toContain('padding-bottom: 0');
      expect(styleText).toContain('padding-left: var(--app-padding-sm)');
      expect(styleText).toContain('padding-inline: 0');
      expect(styleText).toContain('padding-right: 0');
      expect(styleText).toContain('[data-diffs-header=default]');
      expect(styleText).toContain('min-height: auto');
      expect(styleText).toContain('padding-bottom: var(--app-padding-sm)');
      expect(styleText).not.toContain('[data-diffs-header] {');
    });

    document.documentElement.dataset.theme = 'light';
    await waitFor(() => {
      const element = container.querySelector('diffs-container');
      const styleText = Array.from(element?.shadowRoot?.querySelectorAll('style') ?? [])
        .map((style) => style.textContent)
        .join('\n');
      expect(styleText).toContain('color-scheme: light');
    });
  });

  it('不认识的语言标记仍显示代码内容', async () => {
    const { container } = render(
      <XMarkdown content={'```unknownlang\nsome content\n```'} components={MARKDOWN_COMPONENTS} />,
    );

    await waitFor(() => {
      const element = container.querySelector('diffs-container');
      expect(shadowText(element)).toContain('some content');
      expect(lineNumbers(element)).toEqual(['1']);
    });
    expect(
      container.querySelector('diffs-container')?.shadowRoot?.querySelector('[data-error-message]'),
    ).toBeNull();
  });
});
