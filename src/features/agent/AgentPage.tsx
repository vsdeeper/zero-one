import { App, Flex } from 'antd';
import { useState } from 'react';
import { openPath, toErrorMessage } from '@/lib/api';
import MessageArea from './components/MessageArea';
import PlanCards from './components/PlanCards';
import PlanTabs from './components/PlanTabs';
import QuestionCard from './components/QuestionCard';
import SenderArea from './components/SenderArea';
import WorkspaceBar from './components/WorkspaceBar';
import { useWorkspaces } from './hooks/use-workspaces';
import type { AgentPageProps } from './types';
import styles from './AgentPage.module.css';

/** 聊天页：消息、工具调用、插话、工作区与模型选择 */
export default function AgentPage({ chat }: AgentPageProps) {
  const { message } = App.useApp();
  const workspaces = useWorkspaces(chat.selectWorkspace);
  const unavailable = workspaces.selected ? !workspaces.selected.available : true;
  const hasModels = chat.modelOptions.length > 0;
  const inputDisabled = !hasModels || unavailable;
  const [hiddenPlanId, setHiddenPlanId] = useState<string>();
  const currentPlan = chat.plans.find(
    (plan) => plan.status === 'pending' || plan.status === 'running',
  );
  const planVisible = Boolean(currentPlan && hiddenPlanId !== currentPlan.id);
  const questionOpen = Boolean(chat.pendingQuestion);

  const hidePlan = () => {
    if (currentPlan) setHiddenPlanId(currentPlan.id);
  };
  const togglePlan = () => {
    if (!currentPlan) return;
    setHiddenPlanId((current) => (current === currentPlan.id ? undefined : currentPlan.id));
  };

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
      <MessageArea messages={chat.messages} onSend={chat.send} onApprove={chat.approve} />
      <PlanCards
        plan={planVisible && !questionOpen ? currentPlan : undefined}
        runningMode={chat.runningMode}
        executingPlanId={chat.executingPlanId}
        running={chat.running}
        onExecute={(planId) => {
          void chat.executePlan(planId);
        }}
        onOpen={(planId) => {
          void chat.loadPlan(planId).then((plan) => {
            if (!plan?.bodyAvailable || !plan.bodyPath) return;
            return openPath(plan.bodyPath, workspaces.selected?.rootPath ?? '').catch((error) => {
              message.error(toErrorMessage(error));
            });
          });
        }}
        onHide={hidePlan}
      />
      <PlanTabs hasPlan={Boolean(currentPlan)} visible={planVisible} onToggle={togglePlan} />
      {chat.pendingQuestion && (
        <QuestionCard
          key={chat.pendingQuestion.callId}
          questions={chat.pendingQuestion.questions}
          drafts={chat.questionDrafts}
          onDraftChange={chat.updateQuestionDraft}
          onSubmit={chat.submitQuestionAnswers}
        />
      )}
      <SenderArea
        running={chat.running}
        mode={chat.mode}
        inputDisabled={inputDisabled}
        unavailable={unavailable}
        hasModels={hasModels}
        cascaderOptions={chat.cascaderOptions}
        cascaderValue={chat.cascaderValue}
        onCascaderChange={chat.setCascaderValue}
        onModeChange={chat.setMode}
        onSend={chat.send}
        onCancel={chat.cancel}
      />
    </Flex>
  );
}
