import { useCallback, useState } from 'react';
import { useAutoCollapseHold } from '../../../hooks/use-auto-collapse-hold';
import type { TurnFoldExpandState, TurnFoldUserChoice } from '../types';

/** 外层过程折叠：答复开始后自动收起，用户手动展开后保持展开 */
export function useTurnFoldExpanded(
  answerStarted: boolean,
  forceExpanded: boolean,
): TurnFoldExpandState {
  const holdOpen = useAutoCollapseHold(answerStarted);
  const [userChoice, setUserChoice] = useState<TurnFoldUserChoice>(null);
  const [seenAnswer, setSeenAnswer] = useState(answerStarted);

  if (answerStarted !== seenAnswer) {
    setSeenAnswer(answerStarted);
    // 答复后又继续调用工具时，把用户收起清掉，避免进行中的过程被藏住
    if (!answerStarted && userChoice === 'collapsed') {
      setUserChoice(null);
    }
  }

  const autoExpanded = !answerStarted || holdOpen;
  const expanded =
    forceExpanded || userChoice === 'expanded' || (userChoice !== 'collapsed' && autoExpanded);

  const markManualExpand = useCallback(() => {
    if (forceExpanded) return;
    setUserChoice('expanded');
  }, [forceExpanded]);

  const toggle = useCallback(() => {
    if (forceExpanded) return;
    setUserChoice(expanded ? 'collapsed' : 'expanded');
  }, [expanded, forceExpanded]);

  return { expanded, toggle, markManualExpand };
}
