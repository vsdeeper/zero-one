import { PlusOutlined } from '@ant-design/icons';
import type { DragEndEvent } from '@dnd-kit/core';
import { DndContext, KeyboardSensor, PointerSensor, useSensor, useSensors } from '@dnd-kit/core';
import { restrictToVerticalAxis } from '@dnd-kit/modifiers';
import {
  SortableContext,
  sortableKeyboardCoordinates,
  verticalListSortingStrategy,
} from '@dnd-kit/sortable';
import { Button, Flex, Form, Listy } from 'antd';
import type { FormListFieldData } from 'antd/es/form/FormList';
import { useEffect, useRef, useState } from 'react';
import { createBlankProviderModel } from '@/components/model-providers';
import SortableModelRow from './components/SortableModelRow';
import styles from './ModelListEditor.module.css';
import type { ModelListEditorProps } from './types';

const DEFAULT_NAME = 'models';

/** 模型列表：挂在外部 Form 下的 Form.List，校验失败时按信号展开 */
export default function ModelListEditor({
  name = DEFAULT_NAME,
  providerId,
  expandSignal = null,
}: ModelListEditorProps) {
  const [expandedKeys, setExpandedKeys] = useState<string[]>([]);
  const fieldsRef = useRef<FormListFieldData[]>([]);

  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
  );

  useEffect(() => {
    if (!expandSignal?.fieldIndexes.length) return;
    const keys = expandSignal.fieldIndexes
      .map((index) => fieldsRef.current.find((field) => field.name === index)?.key)
      .filter((key): key is number => key != null)
      .map(String);
    if (keys.length === 0) return;
    setExpandedKeys((prev) => [...new Set([...prev, ...keys])]);
  }, [expandSignal]);

  return (
    <Form.List name={name}>
      {(fields, { add, remove, move }) => {
        fieldsRef.current = fields;

        const onDragEnd = ({ active, over }: DragEndEvent) => {
          if (!over || active.id === over.id) return;
          const activeIndex = fields.findIndex((item) => String(item.key) === String(active.id));
          const overIndex = fields.findIndex((item) => String(item.key) === String(over.id));
          if (activeIndex < 0 || overIndex < 0) return;
          move(activeIndex, overIndex);
        };

        return (
          <Flex vertical gap="var(--app-margin-sm)">
            <DndContext
              id="provider-model-list"
              sensors={sensors}
              modifiers={[restrictToVerticalAxis]}
              onDragEnd={onDragEnd}
            >
              <SortableContext
                items={fields.map((item) => String(item.key))}
                strategy={verticalListSortingStrategy}
              >
                <Listy
                  items={fields}
                  rowKey="key"
                  rowHoverable={false}
                  itemRender={(field) => {
                    const key = String(field.key);
                    const expanded = expandedKeys.includes(key);
                    return (
                      <SortableModelRow
                        listName={name}
                        providerId={providerId}
                        field={field}
                        expanded={expanded}
                        onToggle={() => {
                          setExpandedKeys((prev) =>
                            prev.includes(key)
                              ? prev.filter((item) => item !== key)
                              : [...prev, key],
                          );
                        }}
                        onRemove={() => {
                          remove(field.name);
                          setExpandedKeys((prev) => prev.filter((item) => item !== key));
                        }}
                      />
                    );
                  }}
                  classNames={{ root: styles.list }}
                />
              </SortableContext>
            </DndContext>
            <Button
              type="dashed"
              block
              icon={<PlusOutlined />}
              onClick={() => {
                add(createBlankProviderModel());
                queueMicrotask(() => {
                  const last = fieldsRef.current[fieldsRef.current.length - 1];
                  if (!last) return;
                  setExpandedKeys((prev) => [...new Set([...prev, String(last.key)])]);
                });
              }}
            >
              添加模型
            </Button>
          </Flex>
        );
      }}
    </Form.List>
  );
}
