import { Flex } from 'antd';
import FileRender from '../../../FileRender';
import ApprovalCard from './components/ApprovalCard';
import GrepResult from './components/GrepResult';
import PathResult from './components/PathResult';
import QuestionResult from './components/QuestionResult';
import ShellCard from './components/ShellCard';
import TextResult from './components/TextResult';
import type { ToolDetailProps } from './types';

/** 工具卡片的展开内容：区外审批卡内展示路径和结果；失败和空结果统一回退到文本说明。 */
export default function ToolDetail({ part, content, onApprove }: ToolDetailProps) {
  const { name, workspaceRoot } = part;
  const outsideApproval = part.approval != null && part.approval.kind !== 'shell';
  // 放进审批卡时结果不再套一层卡片
  const plain = outsideApproval;
  const fallback =
    content.text != null ? (
      <TextResult segments={content.text} workspaceRoot={workspaceRoot} />
    ) : null;

  let body;
  switch (name) {
    case 'run_shell':
      body = <ShellCard part={part} onApprove={onApprove} />;
      break;
    case 'ask_question':
      body = <QuestionResult part={part} />;
      break;
    case 'grep':
      body = content.grep ? (
        <GrepResult search={content.grep} workspaceRoot={workspaceRoot} plain={plain} />
      ) : (
        fallback
      );
      break;
    case 'list_dir':
    case 'glob':
      body =
        content.items.length > 0 ? (
          <PathResult items={content.items} workspaceRoot={workspaceRoot} plain={plain} />
        ) : (
          fallback
        );
      break;
    case 'read_file':
    case 'write_file':
      body = content.file ? (
        <FileRender file={content.file} maxHeight autoHideScrollbar plain={plain} />
      ) : (
        fallback
      );
      break;
    case 'edit_file':
      body = content.diff ? (
        <FileRender diff={content.diff} maxHeight autoHideScrollbar plain={plain} />
      ) : (
        fallback
      );
      break;
    default:
      body = fallback;
  }

  if (outsideApproval) {
    const status = part.approvalStatus ?? 'pending';
    const running = (part.toolStatus ?? 'loading') === 'loading';
    return (
      <ApprovalCard
        part={part}
        onApprove={onApprove}
        result={status !== 'pending' && !running ? body : undefined}
      />
    );
  }

  return (
    <Flex vertical gap="var(--app-margin-sm)" style={{ width: '100%' }}>
      {body}
    </Flex>
  );
}
