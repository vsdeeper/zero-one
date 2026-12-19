import { App, Form } from 'antd';
import { useEffect, useMemo, useState } from 'react';
import {
  buildProviderModelFromListed,
  listSelectableReasoningTiers,
  normalizeProviderModel,
  refreshListedTokenLimits,
  withOffLevelFirst,
  useProvidersSettings,
} from '@/components/model-providers';
import { getProviderCatalogItem, PROVIDER_CATALOG } from '@/constants/provider-catalog';
import {
  deleteProviderSecret,
  hasProviderSecret,
  listProviderModels,
  setProviderSecret,
  toErrorMessage,
} from '@/lib/api';
import type { ListedProviderModel, ProviderEntry, ProviderModel } from '@/types/provider';

export type ProviderEditFormValues = {
  providerId: string;
  apiKey?: string;
  models: ProviderModel[];
};

type UseProviderEditPaneParams = {
  editingId: string | null;
  onClose: () => void;
};

/** 供应商编辑表单：读盘、密钥、拉模型与保存/删除 */
export function useProviderEditPane({ editingId, onClose }: UseProviderEditPaneParams) {
  const { message } = App.useApp();
  const { settings, upsertEntry, removeEntry } = useProvidersSettings();
  const [form] = Form.useForm<ProviderEditFormValues>();
  const [saving, setSaving] = useState(false);
  const [secretStatus, setSecretStatus] = useState<{ id: string; has: boolean } | null>(null);
  const [listedModels, setListedModels] = useState<ListedProviderModel[]>([]);
  const [selectOpen, setSelectOpen] = useState(false);
  const [fetching, setFetching] = useState(false);

  const existingIds = useMemo(
    () => new Set(settings.items.map((item) => item.id)),
    [settings.items],
  );

  const availableProviders = useMemo(
    () =>
      PROVIDER_CATALOG.filter((item) => item.id === editingId || !existingIds.has(item.id)).map(
        (item) => ({ value: item.id, label: item.label }),
      ),
    [editingId, existingIds],
  );

  const providerId = Form.useWatch('providerId', form) ?? editingId ?? '';
  const watchedModels = Form.useWatch('models', form);
  const models = (watchedModels ?? []).filter((item): item is ProviderModel =>
    Boolean(item && typeof item.id === 'string'),
  );
  const catalog = getProviderCatalogItem(providerId);
  const defaultProviderId = availableProviders[0]?.value ?? '';
  // 结果按供应商 ID 记录：切换后旧供应商的状态自动失效
  const hasSecret = secretStatus !== null && secretStatus.id === editingId && secretStatus.has;

  useEffect(() => {
    const entry = editingId ? settings.items.find((item) => item.id === editingId) : undefined;
    const id = entry?.id ?? defaultProviderId;

    form.setFieldsValue({
      providerId: id,
      apiKey: undefined,
      models: (entry?.models ?? []).map((model) => ({
        ...model,
        reasoningLevels: withOffLevelFirst(model.reasoningLevels),
      })),
    });

    if (!entry?.id) return;
    const entryId = entry.id;
    let cancelled = false;
    void hasProviderSecret(entryId)
      .catch(() => false)
      .then((has) => {
        if (!cancelled) setSecretStatus({ id: entryId, has });
      });
    return () => {
      cancelled = true;
    };
  }, [editingId, settings.items, defaultProviderId, form]);

  const fetchModels = async () => {
    if (!providerId) {
      message.warning('请先选择供应商');
      return;
    }
    const draftKey = form.getFieldValue('apiKey')?.trim() || null;
    if (!draftKey && !hasSecret) {
      message.warning('请先填写 API 密钥');
      return;
    }
    setFetching(true);
    try {
      const listed = await listProviderModels({
        providerId,
        baseUrl: catalog?.baseUrl ?? null,
        apiKey: draftKey,
      });
      setListedModels(listed);
      setSelectOpen(true);
    } catch (error) {
      message.error(toErrorMessage(error));
    } finally {
      setFetching(false);
    }
  };

  const applySelectedModels = (selectedIds: string[]) => {
    const listedById = new Map(listedModels.map((item) => [item.id, item]));
    const existingById = new Map(models.map((item) => [item.id, item]));
    const next: ProviderModel[] = [];
    for (const id of selectedIds) {
      const existing = existingById.get(id);
      if (existing) {
        const listed = listedById.get(id);
        const refreshed = listed ? refreshListedTokenLimits(existing, listed) : existing;
        if (listed?.effortSupportedLevels) {
          const allowed = new Set(listSelectableReasoningTiers(listed.effortSupportedLevels));
          // 再次拉取时刷新支持集，并去掉接口已不再返回的档位；保留仍合法档位上的自定义映射
          next.push({
            ...refreshed,
            effortSupportedLevels: listed.effortSupportedLevels,
            reasoningLevels: withOffLevelFirst(
              (refreshed.reasoningLevels ?? []).filter((item) => allowed.has(item.tier)),
            ),
          });
        } else {
          next.push({
            ...refreshed,
            reasoningLevels: withOffLevelFirst(refreshed.reasoningLevels),
          });
        }
        continue;
      }
      const listed = listedById.get(id);
      next.push(
        listed
          ? buildProviderModelFromListed(listed, providerId)
          : buildProviderModelFromListed({ id }, providerId),
      );
    }
    form.setFieldsValue({ models: next });
    setSelectOpen(false);
  };

  const handleSave = async (values: ProviderEditFormValues) => {
    setSaving(true);
    try {
      const id = values.providerId;
      const key = values.apiKey?.trim();
      if (key) {
        await setProviderSecret(id, key);
      }

      const storedModels = (form.getFieldValue('models') ?? []) as Partial<ProviderModel>[];
      const entry: ProviderEntry = {
        id,
        // 推理关闭时档位字段未挂载，提交值不含 reasoningLevels / 支持集，从表单存储取回
        models: values.models
          .map((item, index) =>
            normalizeProviderModel({
              ...item,
              reasoningLevels: item.reasoningLevels ?? storedModels[index]?.reasoningLevels,
              effortSupportedLevels:
                item.effortSupportedLevels ?? storedModels[index]?.effortSupportedLevels,
              listedContextWindow:
                item.listedContextWindow ?? storedModels[index]?.listedContextWindow,
              listedMaxOutputTokens:
                item.listedMaxOutputTokens ?? storedModels[index]?.listedMaxOutputTokens,
            }),
          )
          .filter((item): item is ProviderModel => item !== null),
      };
      await upsertEntry(entry);
      message.success('已保存');
      onClose();
    } catch (error) {
      message.error(toErrorMessage(error));
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async () => {
    if (!editingId) return;
    setSaving(true);
    try {
      await removeEntry(editingId);
      await deleteProviderSecret(editingId);
      message.success('已删除');
      onClose();
    } catch (error) {
      message.error(toErrorMessage(error));
    } finally {
      setSaving(false);
    }
  };

  return {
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
  };
}
