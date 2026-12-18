import { Button, Checkbox, Flex, Input, Modal, Typography } from 'antd';
import { useMemo, useState } from 'react';
import type { ListedProviderModel } from '@/types/provider';
import styles from './SelectModelsModal.module.css';

type SelectModelsModalProps = {
  open: boolean;
  models: ListedProviderModel[];
  /** 当前已选模型 id；与可用列表无交集时默认全选 */
  initialSelectedIds: string[];
  onCancel: () => void;
  onConfirm: (selectedIds: string[]) => void;
};

/** 已选与可用列表有交集则保留；否则默认全选 */
function resolveInitialSelected(initialIds: string[], availableIds: string[]): string[] {
  const matched = initialIds.filter((id) => availableIds.includes(id));
  return matched.length > 0 ? matched : [...availableIds];
}

/** 「获取可用模型」后的勾选弹窗 */
export default function SelectModelsModal({
  open,
  models,
  initialSelectedIds,
  onCancel,
  onConfirm,
}: SelectModelsModalProps) {
  const allIds = useMemo(() => models.map((model) => model.id), [models]);
  const [keyword, setKeyword] = useState('');
  const [selected, setSelected] = useState<string[]>(() =>
    resolveInitialSelected(initialSelectedIds, allIds),
  );
  const [prevOpen, setPrevOpen] = useState(open);

  // 打开当次渲染就重算勾选；afterOpenChange 要等动画结束，期间会先闪出旧勾选
  if (open !== prevOpen) {
    setPrevOpen(open);
    if (open) {
      setKeyword('');
      setSelected(resolveInitialSelected(initialSelectedIds, allIds));
    }
  }

  const filtered = useMemo(() => {
    const q = keyword.trim().toLowerCase();
    if (!q) return models;
    return models.filter(
      (model) =>
        model.id.toLowerCase().includes(q) || (model.name?.toLowerCase().includes(q) ?? false),
    );
  }, [keyword, models]);

  const allFilteredSelected =
    filtered.length > 0 && filtered.every((model) => selected.includes(model.id));

  const toggleAllFiltered = () => {
    if (allFilteredSelected) {
      const remove = new Set(filtered.map((model) => model.id));
      setSelected((prev) => prev.filter((id) => !remove.has(id)));
      return;
    }
    setSelected((prev) => {
      const next = new Set(prev);
      filtered.forEach((model) => next.add(model.id));
      return [...next];
    });
  };

  return (
    <Modal
      title="选择模型"
      open={open}
      onCancel={onCancel}
      footer={
        <Flex justify="flex-end" gap={8}>
          <Button onClick={onCancel}>取消</Button>
          <Button type="primary" onClick={() => onConfirm(selected)}>
            更新列表
          </Button>
        </Flex>
      }
      destroyOnHidden
    >
      <Flex vertical gap={12} className={styles.body}>
        <Typography.Paragraph type="secondary" className={styles.hint}>
          以下是模型供应商的可用模型，勾选的模型即为模型列表。
        </Typography.Paragraph>
        <Flex align="center" gap={12}>
          <Input
            allowClear
            placeholder="搜索模型"
            value={keyword}
            onChange={(event) => setKeyword(event.target.value)}
            className={styles.search}
          />
          <Button type="link" onClick={toggleAllFiltered}>
            {allFilteredSelected ? '取消全选' : '全选'}
          </Button>
        </Flex>
        <div className={styles.list}>
          <Checkbox.Group
            value={selected}
            onChange={(values) => setSelected(values as string[])}
            style={{ width: '100%' }}
          >
            <Flex vertical gap={8}>
              {filtered.map((model) => (
                <Checkbox key={model.id} value={model.id}>
                  {model.id}
                </Checkbox>
              ))}
            </Flex>
          </Checkbox.Group>
        </div>
      </Flex>
    </Modal>
  );
}
