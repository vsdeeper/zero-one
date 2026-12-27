/** 代码块语言标记可能带有附加信息，只取第一个词作为语言 */
export function getCodeLanguage(lang: string | undefined, className: string | undefined): string {
  const source = lang || className?.replace(/^language-/, '') || '';
  return source.trim().split(/\s+/)[0] ?? '';
}

/** 代码内容可能是字符串以外的节点，只保留字符串内容 */
export function getCodeText(children: unknown): string {
  return typeof children === 'string' ? children.replace(/\n$/, '') : '';
}

/**
 * 编辑参数是片段，两端都缺尾换行时补齐以免 diff 库重复画缺换行提示；
 * 只有尾换行状态确实不同时才保留差异。
 */
export function normalizeDiffContents(oldContents: string, newContents: string) {
  const oldTerminated = oldContents.endsWith('\n');
  const newTerminated = newContents.endsWith('\n');
  if (oldTerminated !== newTerminated) {
    return [oldContents, newContents] as const;
  }
  const normalize = (contents: string) =>
    contents === '' || contents.endsWith('\n') ? contents : `${contents}\n`;
  return [normalize(oldContents), normalize(newContents)] as const;
}

/**
 * 按读取范围的起始行修正行号。
 * @pierre/diffs 的文件视图总是从 1 开始编号，读取指定行范围时需要换成文件中的实际行号。
 */
export function applyStartingLineNumber(container: HTMLElement, startingLine: number) {
  if (startingLine <= 1) return;
  // 回调拿到的是自定义元素，行号位于它的 Shadow DOM 内
  const root: ParentNode = container.shadowRoot ?? container;
  for (const gutter of root.querySelectorAll<HTMLElement>(
    '[data-column-number][data-line-index]',
  )) {
    const index = Number(gutter.getAttribute('data-line-index'));
    if (!Number.isInteger(index) || index < 0) continue;
    const content = gutter.querySelector('[data-line-number-content]');
    const value = String(startingLine + index);
    if (content && content.textContent !== value) content.textContent = value;
  }
}
