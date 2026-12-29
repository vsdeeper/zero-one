import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import GrepResult from './GrepResult';
import styles from './GrepResult.module.css';
import type { GrepResultProps } from './types';

function searchFixture(): GrepResultProps['search'] {
  return {
    pattern: '章节|顺序',
    caseInsensitive: false,
    unparsed: ['docs/broken.md: [无法搜索: denied]'],
    groups: [
      {
        path: 'docs/guide.md',
        openPath: 'D:\\work\\zero-one\\docs\\guide.md',
        matches: Array.from({ length: 103 }, (_, index) => ({
          line: index + 1,
          text: `第 ${index + 1} 行，章节与顺序`,
        })),
      },
      {
        path: 'docs/other.md',
        openPath: 'D:\\work\\zero-one\\docs\\other.md',
        matches: [
          { line: 1, text: '顺序说明' },
          { line: 2, text: '章节说明' },
        ],
      },
    ],
  };
}

describe('GrepResult', () => {
  it('按文件分组一次渲染全部匹配', () => {
    const { container } = render(
      <GrepResult search={searchFixture()} workspaceRoot="D:\\work\\zero-one" />,
    );

    expect(container.querySelector('.ant-listy')).not.toBeNull();
    expect(screen.getByText('103 处')).toBeInTheDocument();
    expect(container.querySelector(`.${styles.line}`)?.getAttribute('style')).toContain(
      'width: 3ch',
    );
    expect(screen.getByText('docs/broken.md: [无法搜索: denied]')).toBeInTheDocument();
    expect(container.querySelectorAll('.ant-listy-item')).toHaveLength(105);
    expect(container.querySelectorAll('.ant-listy-group-header')).toHaveLength(2);
    expect(container.querySelectorAll('mark')).toHaveLength(208);
    expect(screen.getByText('2 处')).toBeInTheDocument();
    expect(
      Array.from(container.querySelectorAll(`.${styles.line}`)).map((line) =>
        line.getAttribute('style'),
      ),
    ).toEqual(expect.arrayContaining([expect.stringContaining('width: 2ch')]));
    expect(screen.queryByRole('button', { name: /显示更多/ })).not.toBeInTheDocument();
    expect(container.querySelectorAll('a')).toHaveLength(2);
  });

  it('复杂正则不高亮，但仍按原文展示匹配行', () => {
    const { container } = render(
      <GrepResult
        search={{
          pattern: '[a-z]+',
          caseInsensitive: false,
          groups: [
            {
              path: 'src/main.rs',
              matches: [{ line: 3, text: 'fn main() {}' }],
            },
          ],
          unparsed: [],
        }}
      />,
    );

    expect(container).toHaveTextContent('fn main() {}');
    expect(container.querySelector('mark')).toBeNull();
  });
});
