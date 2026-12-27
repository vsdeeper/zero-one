import { QuestionCircleOutlined, UnorderedListOutlined } from '@ant-design/icons';
import { Flex, type MenuProps } from 'antd';
import styles from './SenderArea.module.css';

/** + 菜单中的运行模式选项：图标、名称和说明横向排列 */
export const MODE_MENU_ITEMS: NonNullable<MenuProps['items']> = [
  {
    key: 'plan',
    icon: <UnorderedListOutlined className={styles.planModeIcon} />,
    label: (
      <Flex component="span" align="center" gap="var(--app-margin-xs)">
        <span className={styles.modeName}>计划</span>
        <span className={styles.modeDescription}>生成实现计划</span>
      </Flex>
    ),
  },
  {
    key: 'ask',
    icon: <QuestionCircleOutlined className={styles.askModeIcon} />,
    label: (
      <Flex component="span" align="center" gap="var(--app-margin-xs)">
        <span className={styles.modeName}>询问</span>
        <span className={styles.modeDescription}>回答问题，不进行编辑</span>
      </Flex>
    ),
  },
];
