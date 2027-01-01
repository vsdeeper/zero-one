import { App, Flex } from 'antd';
import { useState } from 'react';
import { openPath, toErrorMessage } from '@/lib/api';
import MessageArea from './components/MessageArea';
import PlanCards from './components/PlanCards';
import PlanTabs from './components/PlanTabs';
import QuestionCard from './components/QuestionCard';
import SenderArea from './components/SenderArea';
import { useWorkspaceGitBranch } from './hooks/use-workspace-git-branch';
import type { AgentPageProps } from './types';
import styles from './AgentPage.module.css';

/** 聊天页：消息、工具调用、插话与模型选择 */
export default function AgentPage({ chat, workspace, unavailable }: AgentPageProps) {
  const { message } = App.useApp();
  const branch = useWorkspaceGitBranch(workspace, unavailable, chat.running);
  const hasModels = chat.modelOptions.length > 0;
  const inputDisabled = !hasModels || unavailable || !chat.sessionReady;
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
      <MessageArea
        messages={chat.messages}
        onApprove={chat.sessionReady ? chat.approve : async () => undefined}
        hasMore={chat.hasMoreHistory}
        onLoadMore={chat.loadMoreHistory}
        resetKey={chat.workspaceId}
      />
      <PlanCards
        plan={planVisible && !questionOpen ? currentPlan : undefined}
        runningMode={chat.runningMode}
        executingPlanId={chat.executingPlanId}
        running={chat.running || !chat.sessionReady}
        onExecute={(planId) => {
          if (!chat.sessionReady) return;
          void chat.executePlan(planId);
        }}
        onOpen={(planId) => {
          void chat.loadPlan(planId).then((plan) => {
            if (!plan?.bodyAvailable || !plan.bodyPath) return;
            return openPath(plan.bodyPath, workspace?.rootPath ?? '').catch((error) => {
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
          onSubmit={chat.sessionReady ? chat.submitQuestionAnswers : async () => false}
        />
      )}
      <SenderArea
        running={chat.running}
        mode={chat.mode}
        inputDisabled={inputDisabled}
        sessionReady={chat.sessionReady}
        unavailable={unavailable}
        chatWorkspace={workspace?.kind === 'chat'}
        branch={branch}
        hasModels={hasModels}
        cascaderOptions={chat.cascaderOptions}
        cascaderValue={chat.cascaderValue}
        onCascaderChange={chat.setCascaderValue}
        onModeChange={chat.setMode}
        onSend={chat.send}
        onCancel={chat.cancel}
        usage={chat.usage}
      />
    </Flex>
  );
}
