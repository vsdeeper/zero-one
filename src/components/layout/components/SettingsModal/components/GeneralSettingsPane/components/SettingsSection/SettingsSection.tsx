import { QuestionCircleOutlined } from '@ant-design/icons';
import { Flex, Listy, Tooltip, Typography } from 'antd';
import type { SettingsRow } from '../../../../types';
import styles from './SettingsSection.module.css';

type SettingsSectionProps = {
  title: string;
  rows: SettingsRow[];
};

/** 设置分组：标题 + 描边卡片内的「标签 / 控件」列表 */
export default function SettingsSection({ title, rows }: SettingsSectionProps) {
  return (
    <Flex vertical gap={12}>
      <Typography.Title level={5} className={styles.title}>
        {title}
      </Typography.Title>
      <Listy
        items={rows}
        rowKey={(row) => row.key}
        rowHoverable={false}
        itemRender={(row) => (
          <Flex align="center" justify="space-between" gap={12}>
            <Flex align="center" gap={6}>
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
