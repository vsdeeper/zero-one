import { Typography } from 'antd';
import { Fragment } from 'react';
import { useOpenPath } from './hooks/use-open-path';
import styles from './ToolText.module.css';
import type { ToolTextProps } from './types';

/** 工具卡片中的说明文字：正则表达式和文件名模式放进代码样式，路径可点击并用系统默认程序打开 */
export default function ToolText({ segments, workspaceRoot }: ToolTextProps) {
  const openPath = useOpenPath();

  return (
    <Typography.Text className={styles.text}>
      {segments.map((segment, index) => {
        if (segment.highlight) {
          return (
            <mark key={index} className={styles.highlight}>
              {segment.text}
            </mark>
          );
        }
        if (segment.tagged) {
          return (
            <Typography.Text key={index} code>
              {segment.text}
            </Typography.Text>
          );
        }
        if (segment.openPath && workspaceRoot) {
          const target = segment.openPath;
          return (
            <Typography.Link
              key={index}
              className={styles.path}
              role="link"
              tabIndex={0}
              onClick={(event) => {
                event.stopPropagation();
                void openPath(target, workspaceRoot);
              }}
              onKeyDown={(event) => {
                if (event.key !== 'Enter' && event.key !== ' ') return;
                event.preventDefault();
                event.stopPropagation();
                void openPath(target, workspaceRoot);
              }}
            >
              {segment.text}
            </Typography.Link>
          );
        }
        return <Fragment key={index}>{segment.text}</Fragment>;
      })}
    </Typography.Text>
  );
}
