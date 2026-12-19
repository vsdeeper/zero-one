import { DeleteOutlined, PlusOutlined } from '@ant-design/icons';
import { Button, Flex, Form, Input, Popconfirm, Select, Typography } from 'antd';
import {
  listSelectableReasoningTiers,
  resolveReasoningApiValue,
  REASONING_TIERS,
} from '@/components/model-providers';
import type { ProviderModel, ReasoningTier } from '@/types/provider';
import styles from './ReasoningLevelsField.module.css';

type ReasoningLevelsFieldProps = {
  listName: string;
  fieldName: number;
  providerId?: string;
  reasoningLevels: ProviderModel['reasoningLevels'] | undefined;
  effortSupportedLevels?: ProviderModel['effortSupportedLevels'];
};

/** 单个模型下的推理档位 Form.List */
export default function ReasoningLevelsField({
  listName,
  fieldName,
  providerId,
  reasoningLevels,
  effortSupportedLevels,
}: ReasoningLevelsFieldProps) {
  const form = Form.useFormInstance();
  const usedTiers = new Set((reasoningLevels ?? []).map((item) => item.tier));
  const selectableTiers = listSelectableReasoningTiers(effortSupportedLevels);

  return (
    <Form.List name={[fieldName, 'reasoningLevels']}>
      {(levelFields, levelOps) => (
        <Flex vertical gap={8}>
          {levelFields.length > 0 ? (
            <Flex gap={8} align="center" className={styles.levelHeader}>
              <Typography.Text type="secondary" className={styles.levelTierCol}>
                档位
              </Typography.Text>
              <Typography.Text type="secondary" className={styles.levelApiCol}>
                API 参数值
              </Typography.Text>
              <span className={styles.levelActionCol} />
            </Flex>
          ) : null}
          {levelFields.map((levelField, levelIndex) => {
            const tier = reasoningLevels?.[levelIndex]?.tier;
            // 旧配置可能含接口未返回的档位，当前行仍须能显示已选值
            const optionTiers =
              tier && !selectableTiers.includes(tier)
                ? REASONING_TIERS.filter((item) => selectableTiers.includes(item) || item === tier)
                : selectableTiers;
            return (
              <Flex key={levelField.key} gap={8} align="center">
                <div className={styles.levelTierCol}>
                  <Form.Item
                    name={[levelField.name, 'tier']}
                    className={styles.levelFieldItem}
                    rules={[{ required: true }]}
                  >
                    <Select
                      allowClear
                      placeholder="请选择"
                      options={optionTiers.map((item) => ({
                        value: item,
                        label: item,
                        disabled: usedTiers.has(item) && item !== tier,
                      }))}
                      className={styles.levelTierSelect}
                      onChange={(next: ReasoningTier) => {
                        form.setFieldValue(
                          [listName, fieldName, 'reasoningLevels', levelField.name, 'apiValue'],
                          resolveReasoningApiValue(next, providerId),
                        );
                      }}
                    />
                  </Form.Item>
                </div>
                <div className={styles.levelApiCol}>
                  <Form.Item
                    name={[levelField.name, 'apiValue']}
                    className={styles.levelFieldItem}
                    rules={[{ required: true, whitespace: true }]}
                  >
                    <Input placeholder="请输入" />
                  </Form.Item>
                </div>
                <Popconfirm
                  title="确定删除这一档？"
                  okText="删除"
                  cancelText="取消"
                  okButtonProps={{ danger: true }}
                  disabled={levelFields.length <= 1}
                  onConfirm={() => levelOps.remove(levelField.name)}
                >
                  <Button
                    type="text"
                    size="small"
                    shape="circle"
                    danger
                    disabled={levelFields.length <= 1}
                    icon={<DeleteOutlined />}
                    className={styles.levelActionCol}
                  />
                </Popconfirm>
              </Flex>
            );
          })}
          <Button
            type="dashed"
            icon={<PlusOutlined />}
            disabled={levelFields.length >= selectableTiers.length}
            onClick={() => {
              const nextTier = selectableTiers.find((item) => !usedTiers.has(item));
              if (!nextTier) return;
              levelOps.add({
                tier: nextTier,
                apiValue: resolveReasoningApiValue(nextTier, providerId),
              });
            }}
          >
            添加档位
          </Button>
        </Flex>
      )}
    </Form.List>
  );
}
