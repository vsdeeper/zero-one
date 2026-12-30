import type { ApprovalDto } from '@/lib/api';

type OutsideApproval = Exclude<ApprovalDto, { kind: 'shell' }>;

/** 审批卡正文里路径前后的操作说明，路径单独展示以便点击打开 */
export function outsideApprovalPhrase(
  name: string | undefined,
  approval: OutsideApproval,
): { before: string; after: string } {
  if (approval.kind === 'outsideWrite') {
    return name === 'edit_file'
      ? { before: '需要编辑 ', after: ' 文件' }
      : { before: '需要写入 ', after: ' 文件' };
  }
  if (name === 'grep') {
    return { before: '需要在 ', after: ' 中搜索' };
  }
  if (name === 'glob') {
    return { before: '需要在 ', after: ' 中查找文件' };
  }
  if (approval.scope === 'directory' || name === 'list_dir') {
    return { before: '需要读取 ', after: ' 目录' };
  }
  return { before: '需要读取 ', after: ' 文件' };
}
