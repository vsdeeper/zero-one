import { Button, Card, Flex, Form, Input, Popconfirm, Select, Typography } from 'antd';
import { useState } from 'react';
import ModelListEditor from './components/ModelListEditor';
import type { ModelListExpandSignal } from './components/ModelListEditor';
import SelectModelsModal from './components/SelectModelsModal';
import { useProviderEditPane } from './hooks/useProviderEditPane';
import styles from './ProviderEditPane.module.css';

type ProviderEditPaneProps = {
  /** null = 添加模式 */
  editingId: string | null;
  onClose: () => void;
};

/** 供应商内联编辑：密钥进凭据库，模型元数据进 settings */
export default function ProviderEditPane({ editingId, onClose }: ProviderEditPaneProps) {
  const {
    form,
    saving,
    hasSecret,
    listedModels,
    selectOpen,
    setSelectOpen,
    fetching,
    availableProviders,
    providerId,
    models,
    catalog,
    fetchModels,
    applySelectedModels,
    handleSave,
    handleDelete,
  } = useProviderEditPane({ editingId, onClose });
  const [expandSignal, setExpandSignal] = useState<ModelListExpandSignal | null>(null);

  const handleFinishFailed = ({
    errorFields,
  }: {
    errorFields: { name: (string | number)[] }[];
  }) => {
    const fieldIndexes = [
      ...new Set(
        errorFields
          .filter((item) => item.name[0] === 'models' && typeof item.name[1] === 'number')
          .map((item) => item.name[1] as number),
      ),
    ];
    if (fieldIndexes.length === 0) return;
    setExpandSignal((prev) => ({
      nonce: (prev?.nonce ?? 0) + 1,
      fieldIndexes,
    }));
  };

  return (
    <>
      <Card className={styles.card}>
        {editingId ? (
          <div className={styles.delete}>
            <Popconfirm
              title="确定删除这个供应商？将同时删除已保存的 API 密钥。"
              okText="删除"
              cancelText="取消"
              okButtonProps={{ danger: true }}
              onConfirm={() => void handleDelete()}
            >
              <Button type="link" size="small" danger disabled={saving}>
                删除
              </Button>
            </Popconfirm>
          </div>
        ) : null}

        <Form
          form={form}
          layout="vertical"
          className={styles.form}
          onFinish={(values) => void handleSave(values)}
          onFinishFailed={handleFinishFailed}
        >
          <Form.Item
            label="提供商"
            name="providerId"
            rules={[{ required: true, message: '请选择供应商' }]}
          >
            <Select
              placeholder="请选择"
              options={availableProviders}
              disabled={Boolean(editingId)}
              allowClear={!editingId}
            />
          </Form.Item>
          <Form.Item
            label="API 密钥"
            name="apiKey"
            tooltip="密钥由系统安全保存。已保存时可留空，不修改现有密钥。"
          >
            <Input.Password
              placeholder={hasSecret ? '已保存，留空则不修改' : '请输入'}
              autoComplete="off"
            />
          </Form.Item>

          <Flex align="center" justify="space-between" className={styles.modelsHeader}>
            <Typography.Text strong>模型</Typography.Text>
            {catalog?.supportsListModels ? (
              <Button
                loading={fetching}
                type="link"
                size="small"
                onClick={() => void fetchModels()}
              >
                获取可用模型
              </Button>
            ) : null}
          </Flex>

          <ModelListEditor providerId={providerId} expandSignal={expandSignal} />

          <Flex justify="flex-end" gap={8} className={styles.actions}>
            <Button onClick={onClose} disabled={saving}>
              取消
            </Button>
            <Button type="primary" htmlType="submit" loading={saving}>
              保存
            </Button>
          </Flex>
        </Form>
      </Card>

      <SelectModelsModal
        open={selectOpen}
        models={listedModels}
        initialSelectedIds={models.map((item) => item.id)}
        onCancel={() => setSelectOpen(false)}
        onConfirm={applySelectedModels}
      />
    </>
  );
}
