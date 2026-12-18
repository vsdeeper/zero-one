import { Flex, Listy, Tag, Tooltip, Typography } from 'antd';
import type { SnapshotRow } from '../../types';
import { STATUS_TAG } from './constants';

type Props = {
  rows: SnapshotRow[];
};

/** 执行后的云盘快照预览：新增、将清理、将恢复分别标记 */
export default function SnapshotPreviewList({ rows }: Props) {
  return (
    <Listy
      items={rows}
      rowKey={(row) => row.key}
      itemRender={(row) => {
        const tag = STATUS_TAG[row.status];
        return (
          <Flex align="center" justify="space-between" gap={8}>
            <Tooltip title={row.fileName}>
              <Typography.Text
                delete={row.status === 'prune'}
                type={row.status === 'prune' ? 'secondary' : undefined}
              >
                {row.label}
              </Typography.Text>
            </Tooltip>
            {tag ? <Tag color={tag.color}>{tag.text}</Tag> : null}
          </Flex>
        );
      }}
    />
  );
}
