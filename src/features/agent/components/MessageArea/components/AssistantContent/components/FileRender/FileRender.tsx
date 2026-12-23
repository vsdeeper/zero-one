import { File, type PostRenderPhase } from '@pierre/diffs/react';
import { Card } from 'antd';
import { useCallback, useMemo } from 'react';
import { useAutoHideScrollbar } from '../../hooks/use-auto-hide-scrollbar';
import { useCardBodyRef } from '../../hooks/use-card-body-ref';
import { useDocumentTheme } from '../../hooks/use-document-theme';
import { useToolResultBodyHeight } from '../../hooks/use-tool-result-body-height';
import { FILE_RENDER_OPTIONS, FILE_RENDER_SPACING_CSS } from './constants';
import styles from './FileRender.module.css';
import type { FileRenderProps } from './types';
import { applyStartingLineNumber, getCodeLanguage, getCodeText } from './utils';

/** 用 @pierre/diffs 渲染文件内容和 Markdown 代码块，并跟随应用的深浅模式 */
export default function FileRender({
  file,
  block,
  lang,
  className,
  children,
  maxHeight = false,
  autoHideScrollbar = false,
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

  if (!file && !block && !language) {
    return <code>{markdownText}</code>;
  }

  return (
    <Card
      ref={cardRef}
      size="small"
      style={{ width: '100%' }}
      classNames={
        autoHideScrollbar
          ? { body: scrollbar.visible ? `${styles.body} ${styles.visible}` : styles.body }
          : undefined
      }
      styles={{
        body: {
          overflow: 'auto',
          ...(maxHeight && bodyHeight.height != null ? { maxHeight: bodyHeight.height } : {}),
        },
      }}
    >
      <File className={styles.file} file={contents} options={options} />
    </Card>
  );
}
