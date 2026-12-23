import type { MenuItemConfig, MenuKey } from '../../types';

export type AppMenuProps = {
  items: MenuItemConfig[];
  activeKey: MenuKey;
  onSelect: (key: MenuKey) => void;
};
