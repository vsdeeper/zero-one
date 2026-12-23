import { Flex } from 'antd';
import MessageArea from './components/MessageArea';
import SenderArea from './components/SenderArea';
import WorkspaceBar from './components/WorkspaceBar';
import { useWorkspaces } from './hooks/use-workspaces';
import type { AgentPageProps } from './types';
import styles from './AgentPage.module.css';

/** 聊天页：消息、工具调用、插话、工作区与模型选择 */
export default function AgentPage({ chat }: AgentPageProps) {
  const workspaces = useWorkspaces(chat.selectWorkspace);
  const unavailable = workspaces.selected ? !workspaces.selected.available : true;
  const hasModels = chat.modelOptions.length > 0;
  const inputDisabled = !hasModels || unavailable;

  return (
    <Flex vertical className={styles.page}>
      <WorkspaceBar
        workspaces={workspaces.workspaces}
        selectedId={workspaces.selectedId}
        disabled={chat.running}
        onSelect={workspaces.choose}
        onAdd={() => {
          void workspaces.add();
        }}
        onRelocate={(id) => {
          void workspaces.relocate(id);
        }}
        onRemove={(id) => {
          void workspaces.remove(id);
        }}
        onRefresh={() => {
          void workspaces.reload();
        }}
      />
      <MessageArea messages={chat.messages} onSend={chat.send} />
      <SenderArea
        running={chat.running}
        inputDisabled={inputDisabled}
        unavailable={unavailable}
        hasModels={hasModels}
        cascaderOptions={chat.cascaderOptions}
        cascaderValue={chat.cascaderValue}
        onCascaderChange={chat.setCascaderValue}
        onSend={chat.send}
        onCancel={chat.cancel}
      />
    </Flex>
  );
}
