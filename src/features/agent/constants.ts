import type { BubbleListProps } from '@ant-design/x';

/** 默认优先选用的供应商与模型 */
export const DEFAULT_PROVIDER_ID = 'deepseek';
export const DEFAULT_MODEL_ID = 'deepseek-flash';

/** 用户气泡靠右且随内容收缩；助手气泡靠左并铺满对话列 */
export const BUBBLE_ROLES: BubbleListProps['role'] = {
  user: { placement: 'end' },
  assistant: {
    placement: 'start',
    variant: 'borderless',
    // Bubble.List 默认给左侧气泡留 15% 右边距
    style: { paddingInlineEnd: 0 },
    styles: {
      body: { flex: 1, minWidth: 0, width: '100%' },
      content: { width: '100%' },
    },
  },
};

/** 空会话快捷提示 */
export const CHAT_PROMPTS = [
  { key: 'explain', label: '解释这段代码', description: '贴一段代码，说明它在做什么' },
  { key: 'draft', label: '帮我写一个函数', description: '按需求给出可直接改的草稿' },
  { key: 'review', label: '看看这段实现有没有问题', description: '指出风险与可改进处' },
] as const;
