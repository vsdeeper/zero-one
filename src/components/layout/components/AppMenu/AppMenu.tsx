import { Menu } from 'antd';
import type { MenuItemConfig, MenuKey } from '../../types';
import styles from './AppMenu.module.css';

type AppMenuProps = {
  items: MenuItemConfig[];
  activeKey: MenuKey;
  onSelect: (key: MenuKey) => void;
};

/** 侧边栏菜单区，选中态由外部驱动 */
export default function AppMenu({ items, activeKey, onSelect }: AppMenuProps) {
  return (
    <Menu
      className={styles.menu}
      mode="inline"
      selectedKeys={[activeKey]}
      onClick={({ key }) => onSelect(key as MenuKey)}
      items={items.map(({ key, label, Icon }) => ({ key, label, icon: <Icon /> }))}
    />
  );
}
