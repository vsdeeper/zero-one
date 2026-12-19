import { Cascader, Flex } from 'antd';
import { useState } from 'react';
import type { ChatCascaderOption } from '../../types';
import { useCascaderColumnHeaders } from './hooks/use-cascader-column-headers';
import styles from './ModelCascader.module.css';

type ModelCascaderProps = {
  options: ChatCascaderOption[];
  value: string[] | undefined;
  disabled: boolean;
  empty: boolean;
  onChange: (path: string[] | undefined) => void;
};

/** 聊天页模型 / 推理档位级联：下拉两列上方展示弱化列标题 */
export default function ModelCascader({
  options,
  value,
  disabled,
  empty,
  onChange,
}: ModelCascaderProps) {
  const [open, setOpen] = useState(false);
  const { popupRef, columnWidths } = useCascaderColumnHeaders(open);

  return (
    <Cascader
      size="small"
      variant="borderless"
      className={styles.modelSelect}
      // Cascader 默认 controlWidth 184px，长模型名会被截断
      style={{ width: 'max-content' }}
      placeholder={empty ? '暂无可选模型' : '请选择'}
      allowClear={false}
      displayRender={(labels) => <span>{labels.join(' / ')}</span>}
      options={options}
      value={value}
      disabled={disabled}
      onOpenChange={setOpen}
      onChange={(next) => onChange(next?.map(String))}
      popupRender={(menus) => (
        <div ref={popupRef}>
          <Flex className={styles.headers}>
            <span
              className={styles.header}
              style={columnWidths[0] != null ? { width: columnWidths[0] } : undefined}
            >
              模型
            </span>
            {columnWidths.length > 1 ? (
              <span className={styles.header} style={{ width: columnWidths[1] }}>
                推理等级
              </span>
            ) : null}
          </Flex>
          {menus}
        </div>
      )}
    />
  );
}
