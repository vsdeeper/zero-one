import type { ComponentProps } from '@ant-design/x-markdown';

/** 交给文件视图的内容；起始行号用于按读取范围修正行号 */
export type FileRenderFile = {
  name: string;
  contents: string;
  startingLine?: number;
};

export type FileRenderProps = Partial<ComponentProps> & {
  file?: FileRenderFile;
  /** 按工具结果卡片的可用高度限制 Card body */
  maxHeight?: boolean;
  /** 滚动或悬停时显示滚动条，停下或离开后延迟收起 */
  autoHideScrollbar?: boolean;
};
