import { PlusOutlined } from '@ant-design/icons';
import { Bubble, Prompts, Sender, Welcome } from '@ant-design/x';
import { Button, Flex } from 'antd';
import AssistantContent from './components/AssistantContent';
import ModelCascader from './components/ModelCascader';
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
        <Sender
          value={chat.draft}
          loading={chat.running}
          disabled={chat.modelOptions.length === 0}
          placeholder={
            chat.modelOptions.length === 0 ? '请先在设置中添加模型供应商和可用模型。' : '请输入'
          }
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
                <ModelCascader
                  options={chat.cascaderOptions}
                  value={chat.cascaderValue}
                  disabled={chat.running || chat.modelOptions.length === 0}
                  empty={chat.modelOptions.length === 0}
                  onChange={chat.setCascaderValue}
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
