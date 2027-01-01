import type { BubbleListProps } from '@ant-design/x';

/** 主 agent 标识，消息流只展示该 agent 的过程 */
export const MAIN_AGENT_ID = 'main';

/** 插话分隔线文案；是否注入不改变界面用词 */
export const STEER_LABEL = '插话';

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
