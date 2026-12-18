import { SettingOutlined } from '@ant-design/icons';
import { Button } from 'antd';
import styles from './SettingsEntry.module.css';

type SettingsEntryProps = {
  onClick: () => void;
};

/** 侧边栏底部设置入口 */
export default function SettingsEntry({ onClick }: SettingsEntryProps) {
  return (
    <Button type="text" block className={styles.entry} onClick={onClick}>
      <SettingOutlined />
      设置
    </Button>
  );
}
