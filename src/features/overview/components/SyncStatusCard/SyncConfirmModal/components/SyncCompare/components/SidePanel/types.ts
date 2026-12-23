export type Props = {
  label: string;
  time?: Date | string | null;
  /** 上次同步后有改动时的标记文案 */
  tag?: string | null;
  /** 有改动的数据将被覆盖时的提示，悬停标记查看 */
  warning?: string | null;
};
