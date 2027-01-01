import { PlusOutlined } from '@ant-design/icons';
import { Sender } from '@ant-design/x';
import { Button, Dropdown, Flex, Tag } from 'antd';
import { memo, useState } from 'react';
import ModelCascader from './components/ModelCascader';
import UsageBar from './components/UsageBar';
import { MODE_MENU_ITEMS } from './constants';
import type { SenderAreaProps } from './types';
import styles from './SenderArea.module.css';

/** 用户输入区：草稿保存在本组件内，输入时不更新会话状态和消息区 */
function SenderArea({
  running,
  mode,
  inputDisabled,
  sessionReady = true,
  unavailable,
  chatWorkspace = false,
  branch,
  hasModels,
  cascaderOptions,
  cascaderValue,
  onCascaderChange,
  onModeChange,
  onSend,
  onCancel,
  usage,
}: SenderAreaProps) {
  const [draft, setDraft] = useState('');
  const blankDraft = !draft.trim();

  const submit = async (value: string) => {
    if (!value.trim()) return;
    // 发送请求要等本轮结束才返回，提交后先清空输入
    setDraft((current) => (current === value ? '' : current));
    const accepted = await onSend(value);
    if (!accepted) {
      // 未收下时恢复这次输入，期间用户已输入新内容则保留新内容
      setDraft((current) => (current === '' ? value : current));
    }
  };

  return (
    <div className={styles.senderArea}>
      <Sender
        value={draft}
        loading={running}
        disabled={inputDisabled}
        placeholder={
          !hasModels
            ? '请先在设置中添加模型供应商和可用模型。'
            : unavailable
              ? chatWorkspace
                ? '聊天目录不可用，请稍后重试。'
                : '当前工作区不可用，请选择其他工作区或重新指定路径。'
              : running
                ? '执行中，发送的消息将作为插话'
                : '请输入'
        }
        suffix={false}
        onChange={setDraft}
        onKeyDown={(event) => {
          // 组件默认只在内容完全为空时禁用回车提交，仅含空白时仍会提交
          if (event.key === 'Enter' && blankDraft) return false;
          // loading 时 Sender 会拦住自身的回车提交，执行中的插话在这里直接提交
          if (
            running &&
            event.key === 'Enter' &&
            !event.shiftKey &&
            !event.ctrlKey &&
            !event.altKey &&
            !event.metaKey &&
            !event.nativeEvent.isComposing &&
            event.keyCode !== 229
          ) {
            event.preventDefault();
            if (!inputDisabled) void submit(draft);
            return false;
          }
        }}
        onSubmit={(value) => {
          void submit(value);
        }}
        onCancel={() => {
          void onCancel();
        }}
        footer={(_actions, { components }) => (
          <Flex
            align="center"
            justify="space-between"
            gap="var(--app-margin-xs)"
            style={{ width: '100%' }}
          >
            <Flex align="center" gap="small">
              <Dropdown
                trigger={['click']}
                styles={{ itemIcon: { fontSize: 'var(--app-font-size-lg)' } }}
                menu={{
                  items: MODE_MENU_ITEMS,
                  selectedKeys: mode === 'execute' ? [] : [mode],
                  onClick: ({ key }) => onModeChange(key as 'ask' | 'plan'),
                }}
              >
                <Button
                  color="default"
                  variant="filled"
                  shape="circle"
                  icon={<PlusOutlined />}
                  aria-label="更多操作"
                  disabled={!hasModels || !sessionReady}
                  styles={{ root: { borderColor: 'transparent' } }}
                />
              </Dropdown>
              {mode !== 'execute' && (
                <Tag
                  className={styles.modeTag}
                  closable
                  color={mode === 'ask' ? 'success' : 'warning'}
                  onClose={() => onModeChange('execute')}
                >
                  {mode === 'ask' ? '询问' : '计划'}
                </Tag>
              )}
            </Flex>
            <Flex align="center" gap="var(--app-margin-xs)">
              <ModelCascader
                options={cascaderOptions}
                value={cascaderValue}
                disabled={running || !hasModels || !sessionReady}
                empty={!hasModels}
                onChange={onCascaderChange}
              />
              {running ? (
                // 输入区不可用时仍允许取消当前任务
                <components.LoadingButton aria-label="取消" disabled={!sessionReady} />
              ) : (
                <components.SendButton disabled={inputDisabled || blankDraft} />
              )}
            </Flex>
          </Flex>
        )}
      />
      <UsageBar usage={usage} branch={branch} />
    </div>
  );
}

// 属性引用不变时跳过流式消息更新带来的渲染
export default memo(SenderArea);
