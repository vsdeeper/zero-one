import { QuestionCircleOutlined } from '@ant-design/icons';
import { Flex, Listy, Tooltip, Typography } from 'antd';
import styles from './SettingsSection.module.css';
import type { SettingsSectionProps } from './types';

/** 设置分组：标题 + 描边卡片内的「标签 / 控件」列表 */
export default function SettingsSection({ title, rows }: SettingsSectionProps) {
  return (
    <Flex vertical gap="var(--app-margin-sm)">
      <Typography.Title level={5} className={styles.title}>
        {title}
      </Typography.Title>
      <Listy
        items={rows}
        rowKey={(row) => row.key}
        rowHoverable={false}
        itemRender={(row) => (
          <Flex align="center" justify="space-between" gap="var(--app-margin-sm)">
            <Flex align="center" gap="var(--app-margin-xs)">
              <Typography.Text>{row.label}</Typography.Text>
              {row.tooltip ? (
                <Tooltip title={row.tooltip}>
                  <QuestionCircleOutlined className={styles.helpIcon} />
                </Tooltip>
              ) : null}
            </Flex>
            {row.control}
          </Flex>
        )}
        classNames={{ root: styles.card }}
      />
    </Flex>
  );
}
