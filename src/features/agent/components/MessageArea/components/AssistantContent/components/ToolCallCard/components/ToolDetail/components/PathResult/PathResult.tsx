import { Card, Listy } from 'antd';
import ToolText from '../../../ToolText';
import { useToolResultBodyHeight } from '../../../../../../hooks/use-tool-result-body-height';
import styles from './PathResult.module.css';
import type { PathResultProps } from './types';

/** 目录和查找返回的路径类结果，用虚拟列表逐条展示 */
export default function PathResult({ items, workspaceRoot, plain = false }: PathResultProps) {
  const listHeight = useToolResultBodyHeight();
  const rows = items.map((segments, index) => ({ key: index, segments }));
  const lastIndex = rows.length - 1;
  const list = (
    <Listy
      virtual
      // 虚拟列表按 height 计算可见范围；外层卡片的最大高度不会传给它
      height={listHeight.height}
      items={rows}
      rowKey="key"
      classNames={{ root: styles.list }}
      styles={{
        root: {
          width: '100%',
          fontSize: 'var(--app-font-size-sm)',
          lineHeight: 'var(--app-line-height-sm)',
        },
        item: {
          paddingBlock: 'var(--app-padding-xxs)',
          // 审批卡里结果与上方说明左对齐，不再沿用列表默认的左右内边距
          ...(plain ? { paddingInline: 0 } : {}),
          lineHeight: 'var(--app-line-height-sm)',
        },
      }}
      itemRender={(row, index) => (
        <div className={index === lastIndex ? `${styles.item} ${styles.last}` : styles.item}>
          <ToolText segments={row.segments} workspaceRoot={workspaceRoot} />
        </div>
      )}
    />
  );

  if (plain) {
    return (
      <div ref={listHeight.ref} style={{ width: '100%' }}>
        {list}
      </div>
    );
  }

  return (
    <Card
      ref={listHeight.ref}
      size="small"
      style={{ width: '100%' }}
      // 列表自己滚动，卡片内边距清零后滚动条才能贴着卡片边缘
      styles={{ body: { padding: 0 } }}
    >
      {list}
    </Card>
  );
}
