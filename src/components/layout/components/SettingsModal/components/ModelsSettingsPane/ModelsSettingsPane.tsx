import { PlusOutlined } from '@ant-design/icons';
import { App, Button, Card, Flex, Popconfirm, Typography, theme } from 'antd';
import { useCallback, useEffect, useRef, useState } from 'react';
import { getProvidersSettings, useProvidersSettings } from '@/components/model-providers';
import { getProviderCatalogItem, PROVIDER_CATALOG } from '@/constants/provider-catalog';
import { deleteProviderSecret, hasProviderSecret, toErrorMessage } from '@/lib/api';
import ProviderEditPane from './components/ProviderEditPane';
import styles from './ModelsSettingsPane.module.css';

/** 模型供应商：上方说明固定，中间在查看列表与添加/编辑间切换 */
export default function ModelsSettingsPane() {
  const { message } = App.useApp();
  const { token } = theme.useToken();
  const { settings, removeEntry } = useProvidersSettings();
  const [secretMap, setSecretMap] = useState<Record<string, boolean>>({});
  const [deletingId, setDeletingId] = useState<string | null>(null);
  /** undefined = 查看；null = 添加；string = 编辑 */
  const [editingId, setEditingId] = useState<string | null | undefined>(undefined);
  const secretsSeqRef = useRef(0);

  // 从 store 读最新 items，避免 closeEdit 闭包仍是保存前的空列表并盖掉正确结果
  const refreshSecrets = useCallback(async () => {
    const seq = ++secretsSeqRef.current;
    const items = getProvidersSettings().items;
    const entries = await Promise.all(
      items.map(async (item) => {
        try {
          const configured = await hasProviderSecret(item.id);
          return [item.id, configured] as const;
        } catch (error) {
          message.error(toErrorMessage(error));
          return [item.id, false] as const;
        }
      }),
    );
    if (seq !== secretsSeqRef.current) return;
    setSecretMap(Object.fromEntries(entries));
  }, [message]);

  useEffect(() => {
    void refreshSecrets();
  }, [refreshSecrets, settings.items]);

  const openAdd = () => {
    const remaining = PROVIDER_CATALOG.some(
      (item) => !settings.items.some((entry) => entry.id === item.id),
    );
    if (!remaining) {
      message.info('已添加全部可用供应商');
      return;
    }
    setEditingId(null);
  };

  const closeEdit = () => {
    setEditingId(undefined);
    void refreshSecrets();
  };

  const handleDelete = async (id: string) => {
    setDeletingId(id);
    try {
      await removeEntry(id);
      await deleteProviderSecret(id);
      message.success('已删除');
    } catch (error) {
      message.error(toErrorMessage(error));
    } finally {
      setDeletingId(null);
    }
  };

  return (
    <Flex vertical gap="var(--app-margin-xs)">
      <div>
        <Typography.Title level={5} className={styles.title}>
          模型
        </Typography.Title>
        <Typography.Paragraph type="secondary" className={styles.desc}>
          填入各供应商的 API 密钥即可使用其模型。密钥由系统安全保存在本机。
        </Typography.Paragraph>
      </div>

      {editingId !== undefined ? (
        <ProviderEditPane editingId={editingId} onClose={closeEdit} />
      ) : (
        <Flex vertical gap="var(--app-margin-sm)">
          {settings.items.map((item) => {
            const catalog = getProviderCatalogItem(item.id);
            const configured = secretMap[item.id] === true;
            return (
              <Card key={item.id} size="small" className={styles.card}>
                <Flex align="center" justify="space-between" gap="var(--app-margin-sm)">
                  <Flex align="center" gap="var(--app-margin-xs)">
                    <Typography.Text>{catalog?.label ?? item.id}</Typography.Text>
                    <Flex align="center" gap="var(--app-margin-xs)">
                      <span className={configured ? styles.dotOk : styles.dotWarn} aria-hidden />
                      <Typography.Text type="secondary">
                        {configured ? '已配置 API 密钥' : '未配置 API 密钥'}
                      </Typography.Text>
                    </Flex>
                  </Flex>
                  <Flex>
                    <Popconfirm
                      title="确定删除这个供应商？将同时删除已保存的 API 密钥。"
                      okText="删除"
                      cancelText="取消"
                      okButtonProps={{ danger: true }}
                      onConfirm={() => void handleDelete(item.id)}
                    >
                      <Button danger type="link" size="small" loading={deletingId === item.id}>
                        删除
                      </Button>
                    </Popconfirm>
                    <Button type="link" size="small" onClick={() => setEditingId(item.id)}>
                      编辑
                    </Button>
                  </Flex>
                </Flex>
              </Card>
            );
          })}

          <Button
            type="dashed"
            block
            icon={<PlusOutlined />}
            onClick={openAdd}
            styles={{ root: { height: token.controlHeightLG } }}
          >
            添加模型供应商
          </Button>
        </Flex>
      )}
    </Flex>
  );
}
