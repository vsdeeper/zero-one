import { Button, Card, Flex, Listy } from 'antd';
import { useMemo, useState } from 'react';
import ToolText from '../../../ToolText';
import { useAutoHideScrollbar } from '../../../../../../hooks/use-auto-hide-scrollbar';
import { useCardBodyRef } from '../../../../../../hooks/use-card-body-ref';
import { useToolResultBodyHeight } from '../../../../../../hooks/use-tool-result-body-height';
import { GREP_BATCH_SIZE } from './constants';
import styles from './GrepResult.module.css';
import type { GrepResultProps } from './types';
import { highlightGrepText, sliceGrepRows } from './utils';

/** grep 结果按文件分组，在普通文档流中完整展示可变高度内容。 */
export default function GrepResult({ search, workspaceRoot }: GrepResultProps) {
  const [visibleCount, setVisibleCount] = useState(GREP_BATCH_SIZE);
  const bodyHeight = useToolResultBodyHeight();
  const scrollbar = useAutoHideScrollbar();
  const cardRef = useCardBodyRef(bodyHeight.ref, scrollbar);
  const sliced = useMemo(
    () => sliceGrepRows(search.groups, visibleCount),
    [search.groups, visibleCount],
  );
  const bodyClassName = [styles.body, scrollbar.visible ? styles.visible : undefined]
    .filter(Boolean)
    .join(' ');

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
      <Flex vertical>
        <Listy
          classNames={{ root: styles.list }}
          items={sliced.rows}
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
        {sliced.remaining > 0 && (
          <Button
            type="text"
            size="small"
            className={styles.loadMore}
            onClick={() => setVisibleCount((current) => current + GREP_BATCH_SIZE)}
          >
            显示更多（剩余 {sliced.remaining} 条）
          </Button>
        )}
      </Flex>
    </Card>
  );
}
