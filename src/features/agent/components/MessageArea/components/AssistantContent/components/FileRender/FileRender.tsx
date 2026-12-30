import { File, MultiFileDiff, type PostRenderPhase } from '@pierre/diffs/react';
import { Card } from 'antd';
import { useCallback, useMemo } from 'react';
import { useAutoHideScrollbar } from '../../hooks/use-auto-hide-scrollbar';
import { useCardBodyRef } from '../../hooks/use-card-body-ref';
import { useDocumentTheme } from '../../hooks/use-document-theme';
import { useToolResultBodyHeight } from '../../hooks/use-tool-result-body-height';
import { DIFF_RENDER_OPTIONS, FILE_RENDER_OPTIONS, FILE_RENDER_SPACING_CSS } from './constants';
import styles from './FileRender.module.css';
import type { FileRenderProps } from './types';
import {
  applyStartingLineNumber,
  getCodeLanguage,
  getCodeText,
  normalizeDiffContents,
} from './utils';

/** 用 @pierre/diffs 渲染文件、编辑 diff 和 Markdown 代码块，并跟随应用的深浅模式 */
export default function FileRender({
  file,
  diff,
  block,
  lang,
  className,
  children,
  maxHeight = false,
  autoHideScrollbar = false,
  plain = false,
}: FileRenderProps) {
  const themeType = useDocumentTheme();
  const bodyHeight = useToolResultBodyHeight();
  const scrollbar = useAutoHideScrollbar();
  const cardRef = useCardBodyRef(bodyHeight.ref, autoHideScrollbar ? scrollbar : undefined);
  const markdownText = getCodeText(children);
  const language = getCodeLanguage(lang, className);
  const startingLine = file?.startingLine ?? 1;
  const contents = useMemo(
    () =>
      file
        ? {
            name: file.name,
            contents: file.contents,
          }
        : {
            name: language,
            contents: markdownText,
            lang: language || 'text',
          },
    [file, language, markdownText],
  );
  const onPostRender = useCallback(
    (node: HTMLElement, _instance: unknown, phase: PostRenderPhase) => {
      if (phase === 'unmount') return;
      applyStartingLineNumber(node, startingLine);
    },
    [startingLine],
  );
  const options = useMemo(
    () => ({
      ...FILE_RENDER_OPTIONS,
      themeType,
      disableFileHeader: file != null || !language,
      unsafeCSS: FILE_RENDER_SPACING_CSS,
      onPostRender,
    }),
    [file, language, onPostRender, themeType],
  );
  const diffFiles = useMemo(() => {
    if (!diff) return undefined;
    const [oldContents, newContents] = normalizeDiffContents(diff.oldContents, diff.newContents);
    return {
      oldFile: { name: diff.name, contents: oldContents },
      newFile: { name: diff.name, contents: newContents },
    };
  }, [diff]);
  const diffOptions = useMemo(
    () => ({
      ...DIFF_RENDER_OPTIONS,
      themeType,
      unsafeCSS: FILE_RENDER_SPACING_CSS,
    }),
    [themeType],
  );

  if (!file && !diff && !block && !language) {
    return <code>{markdownText}</code>;
  }

  const view = diffFiles ? (
    <MultiFileDiff
      className={styles.file}
      oldFile={diffFiles.oldFile}
      newFile={diffFiles.newFile}
      options={diffOptions}
    />
  ) : (
    <File className={styles.file} file={contents} options={options} />
  );
  const bodyClassName = autoHideScrollbar
    ? scrollbar.visible
      ? `${styles.body} ${styles.visible}`
      : styles.body
    : undefined;
  const bodyStyle = {
    overflow: 'auto' as const,
    ...(maxHeight && bodyHeight.height != null ? { maxHeight: bodyHeight.height } : {}),
  };

  if (plain) {
    return (
      <div ref={bodyHeight.ref} className={bodyClassName} style={{ width: '100%', ...bodyStyle }}>
        {view}
      </div>
    );
  }

  return (
    <Card
      ref={cardRef}
      size="small"
      style={{ width: '100%' }}
      classNames={bodyClassName ? { body: bodyClassName } : undefined}
      styles={{ body: bodyStyle }}
    >
      {view}
    </Card>
  );
}
