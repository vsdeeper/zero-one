import { CodeHighlighter, Think } from '@ant-design/x';
import { XMarkdown } from '@ant-design/x-markdown';
import type { ComponentProps } from '@ant-design/x-markdown';
import { Flex } from 'antd';
import type { ChatPart } from '../../types';
import { formatThinkTitle } from '../../utils';
import TurnFold from './components/TurnFold';

type AssistantContentProps = {
  parts: ChatPart[];
  streaming: boolean;
  startedAt: number;
  endedAt: number | null;
};

function MarkdownCode({ block, lang, className, children }: ComponentProps) {
  const text = typeof children === 'string' ? children.replace(/\n$/, '') : '';
  const language = lang || className?.replace(/^language-/, '') || '';
  if (!block && !language) {
    return <code>{text}</code>;
  }
  return <CodeHighlighter lang={language}>{text}</CodeHighlighter>;
}

const MARKDOWN_COMPONENTS = { code: MarkdownCode };

/** 过程段：思考与后续工具调用；正文不进外层折叠 */
function isProcessPart(part: ChatPart): boolean {
  return part.kind !== 'text';
}

/** 助手气泡：外层折叠只收起思考和工具，正文始终按流式顺序展示 */
export default function AssistantContent({
  parts,
  streaming,
  startedAt,
  endedAt,
}: AssistantContentProps) {
  return (
    <TurnFold startedAt={startedAt} endedAt={endedAt} streaming={streaming}>
      {(expanded) => (
        <Flex vertical gap={12} style={{ width: '100%' }}>
          {parts.map((part, index) => {
            const last = index === parts.length - 1;
            if (isProcessPart(part)) {
              if (!expanded) return null;
              const loading = streaming && last;
              return (
                <Think
                  key={part.id}
                  title={formatThinkTitle(part, loading)}
                  loading={loading}
                  defaultExpanded={false}
                >
                  {part.text}
                </Think>
              );
            }
            return (
              <XMarkdown
                key={part.id}
                content={part.text}
                streaming={streaming && last}
                components={MARKDOWN_COMPONENTS}
              />
            );
          })}
        </Flex>
      )}
    </TurnFold>
  );
}
