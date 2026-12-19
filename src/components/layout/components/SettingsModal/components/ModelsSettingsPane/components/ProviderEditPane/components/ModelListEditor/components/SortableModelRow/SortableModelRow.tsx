import { DeleteOutlined, DownOutlined, HolderOutlined, RightOutlined } from '@ant-design/icons';
import { useSortable } from '@dnd-kit/sortable';
import { CSS } from '@dnd-kit/utilities';
import {
  Button,
  Checkbox,
  Col,
  Flex,
  Form,
  Input,
  InputNumber,
  Popconfirm,
  Row,
  Switch,
  Typography,
} from 'antd';
import type { FormListFieldData } from 'antd/es/form/FormList';
import type { CSSProperties } from 'react';
import {
  createDefaultReasoningLevels,
  kToTokens,
  mapEffortLevelsToReasoning,
  resolveTokenInputMaxK,
  tokensToK,
} from '@/components/model-providers';
import type { ProviderModel } from '@/types/provider';
import ReasoningLevelsField from './components/ReasoningLevelsField';
import styles from './SortableModelRow.module.css';

export type SortableModelRowProps = {
  listName: string;
  providerId?: string;
  field: FormListFieldData;
  expanded: boolean;
  onToggle: () => void;
  onRemove: () => void;
};

/** 可拖拽的单模型卡片：折叠标题 + 字段表单 */
export default function SortableModelRow({
  listName,
  providerId,
  field,
  expanded,
  onToggle,
  onRemove,
}: SortableModelRowProps) {
  const form = Form.useFormInstance();
  const sortableId = String(field.key);
  const {
    attributes,
    listeners,
    setNodeRef,
    setActivatorNodeRef,
    transform,
    transition,
    isDragging,
  } = useSortable({
    id: sortableId,
    disabled: expanded,
    // move() 已改 DOM 顺序；再播布局过渡会与 transform 回弹叠成标题闪一下
    animateLayoutChanges: () => false,
  });

  // 按字段路径 watch（折叠仅 CSS 隐藏，Form.Item 仍挂载）
  const modelId = Form.useWatch([listName, field.name, 'id'], form) as string | undefined;
  const displayName = Form.useWatch([listName, field.name, 'displayName'], form) as
    string | undefined;
  const reasoningEnabled = Form.useWatch([listName, field.name, 'reasoningEnabled'], form) as
    boolean | undefined;
  const reasoningLevels = Form.useWatch([listName, field.name, 'reasoningLevels'], form) as
    ProviderModel['reasoningLevels'] | undefined;
  // 支持集没有可见控件，Form.useWatch 读不到未挂载字段，从 store 取
  const effortSupportedLevels = form.getFieldValue([
    listName,
    field.name,
    'effortSupportedLevels',
  ]) as ProviderModel['effortSupportedLevels'];
  const listedContextWindow = form.getFieldValue([
    listName,
    field.name,
    'listedContextWindow',
  ]) as ProviderModel['listedContextWindow'];
  const listedMaxOutputTokens = form.getFieldValue([
    listName,
    field.name,
    'listedMaxOutputTokens',
  ]) as ProviderModel['listedMaxOutputTokens'];

  const seedReasoningLevelsIfEmpty = (enabled: boolean) => {
    if (!enabled) return;
    const path = [listName, field.name, 'reasoningLevels'] as const;
    const levels = form.getFieldValue(path) as ProviderModel['reasoningLevels'] | undefined;
    if (levels?.length) return;
    const supported = form.getFieldValue([listName, field.name, 'effortSupportedLevels']) as
      ProviderModel['effortSupportedLevels'] | undefined;
    form.setFieldValue(
      path,
      supported?.length
        ? mapEffortLevelsToReasoning(supported, providerId)
        : createDefaultReasoningLevels(providerId),
    );
  };

  const style: CSSProperties = {
    transform: CSS.Translate.toString(transform),
    transition,
    ...(isDragging ? { position: 'relative', zIndex: 1 } : {}),
  };

  return (
    <Flex vertical gap={16} ref={setNodeRef} style={style} className={styles.row}>
      <Flex align="center" gap={8} className={styles.header}>
        {!expanded ? (
          <Button
            type="text"
            size="small"
            shape="circle"
            icon={<HolderOutlined />}
            className={styles.handle}
            ref={setActivatorNodeRef}
            {...attributes}
            {...listeners}
          />
        ) : (
          <span className={styles.handlePlaceholder} />
        )}
        <button type="button" className={styles.toggle} onClick={onToggle}>
          <Typography.Text ellipsis className={styles.title}>
            {displayName || modelId || '未命名模型'}
          </Typography.Text>
        </button>
        <Button
          type="text"
          size="small"
          shape="circle"
          icon={expanded ? <DownOutlined /> : <RightOutlined />}
          onClick={onToggle}
        />
        <Popconfirm
          title="确定删除这个模型？"
          okText="删除"
          cancelText="取消"
          okButtonProps={{ danger: true }}
          onConfirm={onRemove}
        >
          <Button
            type="text"
            size="small"
            shape="circle"
            danger
            icon={<DeleteOutlined />}
            onClick={(event) => event.stopPropagation()}
          />
        </Popconfirm>
      </Flex>

      {/* 折叠用样式隐藏，勿卸载 Form.Item，否则 store 丢字段、标题读不到 */}
      <div className={expanded ? styles.body : styles.bodyHidden} aria-hidden={!expanded}>
        <Row gutter={12}>
          <Col span={12}>
            <Form.Item
              label="模型 ID"
              name={[field.name, 'id']}
              rules={[{ required: true, whitespace: true, message: '请填写模型 ID' }]}
            >
              <Input placeholder="请输入" />
            </Form.Item>
          </Col>
          <Col span={12}>
            <Form.Item label="显示名称" name={[field.name, 'displayName']}>
              <Input placeholder="请输入" />
            </Form.Item>
          </Col>
          <Col span={12}>
            <Form.Item
              label="上下文窗口（K）"
              name={[field.name, 'contextWindow']}
              tooltip="按 K 填写，1K = 1024 token。有上限时不能超过该模型允许的最大值。"
              getValueProps={(value: number | null) => ({ value: tokensToK(value) })}
              getValueFromEvent={(value: number | null) => kToTokens(value)}
            >
              <InputNumber
                style={{ width: '100%' }}
                min={1}
                max={resolveTokenInputMaxK(listedContextWindow)}
                precision={0}
                placeholder="请输入"
              />
            </Form.Item>
          </Col>
          <Col span={12}>
            <Form.Item
              label="最大输出（K）"
              name={[field.name, 'maxOutputTokens']}
              tooltip="按 K 填写，1K = 1024 token。有上限时不能超过该模型允许的最大值。"
              getValueProps={(value: number | null) => ({ value: tokensToK(value) })}
              getValueFromEvent={(value: number | null) => kToTokens(value)}
            >
              <InputNumber
                style={{ width: '100%' }}
                min={1}
                max={resolveTokenInputMaxK(listedMaxOutputTokens)}
                precision={0}
                placeholder="请输入"
              />
            </Form.Item>
          </Col>
          <Col span={24}>
            <Form.Item
              label="输入类型"
              name={[field.name, 'inputTypes']}
              rules={[{ required: true, type: 'array', min: 1, message: '请选择输入类型' }]}
            >
              <Checkbox.Group
                options={[
                  { label: '文本', value: 'text' },
                  { label: '图片', value: 'image' },
                ]}
              />
            </Form.Item>
          </Col>
          <Col span={24}>
            <Form.Item
              className={styles.switchField}
              layout="horizontal"
              labelAlign="start"
              label="推理等级"
              name={[field.name, 'reasoningEnabled']}
              valuePropName="checked"
              tooltip="开关为功能级；档位 off 为任务级无思考"
              colon={false}
              dependencies={[[listName, field.name, 'reasoningLevels']]}
              rules={[
                {
                  validator: async (_, enabled: boolean) => {
                    if (!enabled) return;
                    const levels = form.getFieldValue([listName, field.name, 'reasoningLevels']) as
                      ProviderModel['reasoningLevels'] | undefined;
                    if (!levels?.length) {
                      throw new Error('请至少保留一个推理档位');
                    }
                  },
                },
              ]}
            >
              <Switch onChange={seedReasoningLevelsIfEmpty} />
            </Form.Item>
          </Col>
          {reasoningEnabled ? (
            <Col span={24}>
              <ReasoningLevelsField
                listName={listName}
                fieldName={field.name}
                providerId={providerId}
                reasoningLevels={reasoningLevels}
                effortSupportedLevels={effortSupportedLevels}
              />
            </Col>
          ) : null}
        </Row>
      </div>
    </Flex>
  );
}
