import type { FileDiffOptions, FileOptions } from '@pierre/diffs/react';

/** 文件和代码块沿用库自带的浅色和深色主题，并显示行号 */
export const FILE_RENDER_OPTIONS = {
  theme: { light: 'pierre-light', dark: 'pierre-dark' },
  overflow: 'scroll',
} satisfies FileOptions<undefined, undefined>;

/** 工具卡片宽度有限，编辑结果用单列 unified diff，并省略重复的文件标题栏 */
export const DIFF_RENDER_OPTIONS = {
  ...FILE_RENDER_OPTIONS,
  diffStyle: 'unified',
  diffIndicators: 'classic',
  disableFileHeader: true,
} satisfies FileDiffOptions<undefined, undefined>;

/**
 * 深色模式去掉 pierre-dark 自带底色，改用卡片容器色，避免代码区和 Card 背景不一致。
 * 代码节点默认 contain:content 且自己滚动，外层拿不到溢出尺寸；放开后由 Card body 滚动，滚动条才能用上应用样式。
 * 卡片内容区已有内边距，代码区上下、行号左右和默认标题栏高度/左右内边距不再叠加库自带间距；代码行只保留左侧间距。
 * 默认标题栏只留底部间距，和代码区分开。
 */
export const FILE_RENDER_SPACING_CSS = `
:host {
  --diffs-dark-bg: var(--app-color-bg-container);
}
[data-diffs-header=default] {
  min-height: auto;
  padding-inline: 0;
  padding-bottom: var(--app-padding-sm);
}
[data-code] {
  padding-block: 0;
  padding-top: 0;
  padding-bottom: 0;
  overflow: visible;
  contain: none;
}
[data-column-number] {
  padding-left: 0;
  padding-inline: 0;
}
[data-line] {
  padding-left: var(--app-padding-sm);
  padding-right: 0;
}
`;
