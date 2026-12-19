import { PlusOutlined } from '@ant-design/icons';
import { Bubble, Prompts, Sender, Welcome } from '@ant-design/x';
import { Button, Cascader, Flex, Typography } from 'antd';
import AssistantContent from './components/AssistantContent';
import { BUBBLE_ROLES, CHAT_PROMPTS } from './constants';
import type { AgentChatController } from './hooks/use-agent-chat';
import styles from './AgentPage.module.css';

type AgentPageProps = {
  chat: AgentChatController;
};

/** 无工具的流式聊天页：消息、模型选择与输入 */
export default function AgentPage({ chat }: AgentPageProps) {
  const empty = chat.messages.length === 0;

  return (
    <Flex vertical className={styles.page}>
      <div className={styles.thread}>
        {empty ? (
          <Flex vertical gap={16} className={styles.empty}>
            <Welcome
              title="开始一段对话"
              description="当前还不能改文件或跑命令，可以先提问、解释代码或起草片段。"
            />
            <Prompts
              title="你可以这样问"
              items={CHAT_PROMPTS.map((item) => ({
                key: item.key,
                label: item.label,
                description: item.description,
              }))}
              onItemClick={({ data }) => {
                void chat.send(typeof data.label === 'string' ? data.label : '');
              }}
            />
          </Flex>
        ) : (
          <Bubble.List
            autoScroll
            role={BUBBLE_ROLES}
            items={chat.messages.map((item) => ({
              key: item.id,
              role: item.role,
              content:
                item.role === 'assistant' ? (
                  <AssistantContent
                    parts={item.parts}
                    streaming={item.streaming}
                    startedAt={item.startedAt}
                    endedAt={item.endedAt}
                  />
                ) : (
                  item.content
                ),
            }))}
          />
        )}
      </div>
      <div className={styles.composer}>
        {chat.modelOptions.length === 0 ? (
          <Typography.Text type="secondary">请先在设置中添加模型供应商和可用模型。</Typography.Text>
        ) : null}
        <Sender
          value={chat.draft}
          loading={chat.running}
          disabled={chat.modelOptions.length === 0}
          placeholder="请输入"
          suffix={false}
          onChange={chat.setDraft}
          onSubmit={(value) => {
            void chat.send(value);
          }}
          onCancel={() => {
            void chat.cancel();
          }}
          footer={(actions) => (
            <Flex align="center" justify="space-between" gap={8} style={{ width: '100%' }}>
              <Button
                color="default"
                variant="filled"
                shape="circle"
                icon={<PlusOutlined />}
                aria-label="更多操作"
                disabled={chat.modelOptions.length === 0}
              />
              <Flex align="center" gap={8}>
                <Cascader
                  size="small"
                  variant="borderless"
                  className={styles.modelSelect}
                  // Cascader 默认 controlWidth 184px，长模型名会被截断
                  style={{ width: 'max-content' }}
                  placeholder="请选择"
                  allowClear={false}
                  displayRender={(labels) => <span>{labels.join(' / ')}</span>}
                  options={chat.cascaderOptions}
                  value={chat.cascaderValue}
                  disabled={chat.running}
                  onChange={(value) => chat.setCascaderValue(value?.map(String))}
                />
                {actions}
              </Flex>
            </Flex>
          )}
        />
      </div>
    </Flex>
  );
}
