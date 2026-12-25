import { ArrowLeftOutlined, ArrowRightOutlined } from '@ant-design/icons';
import { Flex } from 'antd';
import {
  CHANGED_TAG,
  LOCAL_DB_TIME_LABEL,
  NEWER_TAG,
  REMOTE_SNAPSHOT_TIME_LABEL,
} from '../../../constants';
import SidePanel from './components/SidePanel';
import styles from './SyncCompare.module.css';
import type { Props } from './types';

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
    <Flex gap="var(--app-margin-sm)">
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
