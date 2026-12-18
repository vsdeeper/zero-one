import { ClusterOutlined, SettingOutlined } from '@ant-design/icons';
import { Flex, Menu, Modal } from 'antd';
import { useState } from 'react';
import { SETTINGS_MODAL_WIDTH, SETTINGS_NAV_WIDTH } from '../../constants';
import GeneralSettingsPane from './components/GeneralSettingsPane';
import ModelsSettingsPane from './components/ModelsSettingsPane';
import type { SettingsNavKey } from './types';
import styles from './SettingsModal.module.css';

type SettingsModalProps = {
  open: boolean;
  onClose: () => void;
};

const NAV_ITEMS = [
  { key: 'general' as const, icon: <SettingOutlined />, label: '通用设置' },
  { key: 'models' as const, icon: <ClusterOutlined />, label: '模型' },
];

/** 设置弹窗：左侧导航（通用设置 / 模型）+ 右侧内容 */
export default function SettingsModal({ open, onClose }: SettingsModalProps) {
  const [nav, setNav] = useState<SettingsNavKey>('general');

  return (
    <Modal
      title="设置"
      width={SETTINGS_MODAL_WIDTH}
      open={open}
      onCancel={onClose}
      footer={null}
      classNames={{ body: styles.body }}
      destroyOnHidden
      afterOpenChange={(isOpen) => {
        // 关闭后再重置，避免下次打开先闪一下旧侧栏页
        if (!isOpen) setNav('general');
      }}
    >
      <Flex className={styles.shell}>
        <Menu
          mode="inline"
          selectedKeys={[nav]}
          items={NAV_ITEMS}
          onClick={({ key }) => setNav(key as SettingsNavKey)}
          className={styles.nav}
          style={{ width: SETTINGS_NAV_WIDTH }}
        />
        <div className={styles.pane}>
          <div className={styles.inset}>
            {nav === 'general' ? <GeneralSettingsPane /> : <ModelsSettingsPane />}
          </div>
        </div>
      </Flex>
    </Modal>
  );
}
