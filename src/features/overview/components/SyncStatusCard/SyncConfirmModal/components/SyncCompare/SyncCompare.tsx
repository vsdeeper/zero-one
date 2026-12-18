import { ArrowLeftOutlined, ArrowRightOutlined } from '@ant-design/icons';
import { Flex } from 'antd';
import {
  CHANGED_TAG,
  LOCAL_DB_TIME_LABEL,
  NEWER_TAG,
  REMOTE_SNAPSHOT_TIME_LABEL,
} from '../../../constants';
import type { Direction, SyncChanges } from '../../types';
import SidePanel from './components/SidePanel';
import styles from './SyncCompare.module.css';

type Props = {
  direction: Direction;
  /** 本机库最后修改时间 */
  localTime?: string | null;
  /** 云盘最新快照的推送时间（取自文件名） */
  remoteTime?: Date | null;
  changes: SyncChanges;
  /** 将被覆盖的一侧有改动时的提示，有值时该侧转为警告态 */
  conflictHint?: string | null;
};

/** 本机 / 云盘对比：箭头指向数据流向，上次同步后有改动的一侧带标记 */
export default function SyncCompare({
  direction,
  localTime,
  remoteTime,
  changes,
  conflictHint,
}: Props) {
  const isPush = direction === 'push';
  const Arrow = isPush ? ArrowRightOutlined : ArrowLeftOutlined;
  // 只有一侧改动时它就是较新的一侧；两侧都改动时无所谓新旧，只标「有改动」
  const tag = changes.local && changes.remote ? CHANGED_TAG : NEWER_TAG;

  return (
    <Flex gap={12}>
      <SidePanel
        label={LOCAL_DB_TIME_LABEL}
        time={localTime}
        tag={changes.local ? tag : null}
        warning={changes.local && !isPush ? conflictHint : null}
      />
      <Arrow className={styles.arrow} />
      <SidePanel
        label={REMOTE_SNAPSHOT_TIME_LABEL}
        time={remoteTime}
        tag={changes.remote ? tag : null}
        warning={changes.remote && isPush ? conflictHint : null}
      />
    </Flex>
  );
}
