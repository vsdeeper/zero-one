import { Card, Flex, Listy } from 'antd';
import { useMemo } from 'react';
import ToolText from '../../../ToolText';
import { useAutoHideScrollbar } from '../../../../../../hooks/use-auto-hide-scrollbar';
import { useCardBodyRef } from '../../../../../../hooks/use-card-body-ref';
import { useToolResultBodyHeight } from '../../../../../../hooks/use-tool-result-body-height';
import styles from './GrepResult.module.css';
import type { GrepResultProps } from './types';
import { highlightGrepText, toGrepRows } from './utils';

/** grep 结果按文件分组，在普通文档流中完整展示可变高度内容。 */
export default function GrepResult({ search, workspaceRoot, plain = false }: GrepResultProps) {
  const bodyHeight = useToolResultBodyHeight();
  const scrollbar = useAutoHideScrollbar();
  const cardRef = useCardBodyRef(bodyHeight.ref, scrollbar);
  const rows = useMemo(() => toGrepRows(search.groups), [search.groups]);
  const bodyClassName = [styles.body, scrollbar.visible ? styles.visible : undefined]
    .filter(Boolean)
    .join(' ');

  const body = (
    <Flex vertical>
      <Listy
        classNames={{ root: styles.list }}
        items={rows}
        rowKey="key"
        group={{
          key: (row) => row.path,
          title: (_path, rows) => {
            const first = rows[0];
            if (!first) return null;
            return (
              <Flex align="baseline" justify="space-between" gap="var(--app-margin-sm)">
                <div className={styles.path}>
                  <ToolText
                    segments={[
                      {
                        text: first.path,
                        ...(first.openPath ? { openPath: first.openPath } : {}),
                      },
                    ]}
                    workspaceRoot={workspaceRoot}
                  />
                </div>
                <span className={styles.count}>{first.totalMatches} 处</span>
              </Flex>
            );
          },
        }}
        itemRender={(row) => (
          <Flex align="flex-start" gap="var(--app-margin-sm)">
            <span className={styles.line} style={{ width: row.lineWidth }}>
              {row.line}
            </span>
            <div className={styles.snippet}>
              <ToolText
                segments={highlightGrepText(row.text, search.pattern, search.caseInsensitive)}
                workspaceRoot={workspaceRoot}
              />
            </div>
          </Flex>
        )}
        styles={{
          root: {
            width: '100%',
            fontSize: 'var(--app-font-size-sm)',
            lineHeight: 'var(--app-line-height-sm)',
          },
          item: {
            paddingBlock: 'var(--app-padding-xxs)',
            paddingInline: 'var(--app-padding-sm)',
          },
          groupHeader: {
            paddingBlock: 'var(--app-padding-xxs)',
            paddingInline: 'var(--app-padding-sm)',
          },
        }}
      />
      {search.unparsed.length > 0 && (
        <div className={styles.unparsed}>
          <ToolText
            segments={[{ text: search.unparsed.join('\n') }]}
            workspaceRoot={workspaceRoot}
          />
        </div>
      )}
    </Flex>
  );

  if (plain) {
    return (
      <div
        ref={bodyHeight.ref}
        className={bodyClassName}
        style={{
          width: '100%',
          overflow: 'auto',
          ...(bodyHeight.height != null ? { maxHeight: bodyHeight.height } : {}),
        }}
      >
        {body}
      </div>
    );
  }

  return (
    <Card
      ref={cardRef}
      size="small"
      style={{ width: '100%' }}
      classNames={{ body: bodyClassName }}
      styles={{
        body: {
          padding: 0,
          overflow: 'auto',
          ...(bodyHeight.height != null ? { maxHeight: bodyHeight.height } : {}),
        },
      }}
    >
      {body}
    </Card>
  );
}
