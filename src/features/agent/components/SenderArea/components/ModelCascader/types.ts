import type { ChatCascaderOption } from '../../../../types';

export type ModelCascaderProps = {
  options: ChatCascaderOption[];
  value: string[] | undefined;
  disabled: boolean;
  empty: boolean;
  onChange: (path: string[] | undefined) => void;
};
