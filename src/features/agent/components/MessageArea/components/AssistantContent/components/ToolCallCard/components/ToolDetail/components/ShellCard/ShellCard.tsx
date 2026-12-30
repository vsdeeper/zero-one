import { FileOutlined } from '@ant-design/icons';
import { Card, Divider, Flex } from 'antd';
import { useEffect, useRef, useState } from 'react';
import FileRender from '../../../../../FileRender';
import ApprovalActions from '../ApprovalActions';
import ApprovalRisks from '../ApprovalRisks';
import styles from './ShellCard.module.css';
import type { ShellCardProps } from './types';
import { shellCommand } from './utils';

/** 执行命令工具卡：聚焦命令、脚本与输出，审批通过后才展示输出 */
export default function ShellCard({ part, onApprove }: ShellCardProps) {
  const [following, setFollowing] = useState(true);
  const outputRef = useRef<HTMLPreElement>(null);
  const approval = part.approval?.kind === 'shell' ? part.approval : undefined;
  const command = shellCommand(part);
  const running = part.toolStatus === 'loading';
  const status = part.approvalStatus ?? 'pending';
  // 命令都要先审批，审批到达前还没有开始执行
  const showOutput = approval ? status === 'allowed' : !running;
  const text = running ? (part.liveOutput ?? '') : (part.output ?? '');

  useEffect(() => {
    if (!following || !outputRef.current) return;
    outputRef.current.scrollTop = outputRef.current.scrollHeight;
  }, [following, text]);

  let output;
  if (!showOutput) {
    output = null;
  } else if (text.length === 0) {
    output = <span className={styles.hint}>{running ? '正在等待输出…' : '无输出'}</span>;
  } else {
    output = (
      <pre
        ref={outputRef}
        className={styles.output}
        onScroll={(event) => {
          const element = event.currentTarget;
          const atBottom = element.scrollHeight - element.scrollTop - element.clientHeight <= 24;
          setFollowing(atBottom);
        }}
      >
        {text}
      </pre>
    );
  }

  return (
    <Card
      size="small"
      style={{ width: '100%' }}
      title={approval ? '审批' : '命令'}
      styles={{ title: { fontWeight: 'normal', color: 'var(--app-color-text-tertiary)' } }}
      extra={approval && <ApprovalActions part={part} onApprove={onApprove} />}
    >
      <Flex vertical gap="var(--app-margin-xs)">
        {command && <pre className={styles.code}>{command}</pre>}
        {approval &&
          status === 'pending' &&
          (approval.scripts.length > 0 || approval.risks.length > 0) && (
            <>
              <Divider dashed style={{ margin: 0 }} />
              {approval.scripts.length > 0 && (
                <Flex vertical gap="var(--app-margin-xs)">
                  {approval.scripts.map((script) => (
                    <Flex key={script.path} vertical gap="var(--app-margin-xxs)">
                      <Flex align="center" gap="var(--app-margin-xxs)" className={styles.hint}>
                        <FileOutlined aria-hidden />
                        <span>{script.path}</span>
                        {script.truncated && <span>· 仅显示开头</span>}
                      </Flex>
                      <FileRender
                        file={{ name: script.path, contents: script.content }}
                        maxHeight
                        autoHideScrollbar
                      />
                    </Flex>
                  ))}
                </Flex>
              )}
              <ApprovalRisks risks={approval.risks} />
            </>
          )}
        {output && (
          <>
            {command ? <Divider dashed style={{ margin: 0 }} /> : null}
            {output}
          </>
        )}
      </Flex>
    </Card>
  );
}
