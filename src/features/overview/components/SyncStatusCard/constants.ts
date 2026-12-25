import { SNAPSHOT_KEEP } from '@/constants/generated/syncConstants';

/** 卡片与字段文案 */
export const CARD_TITLE = '数据同步';
export const REMOTE_DIR_LABEL = '云盘目录';
export const LAST_SYNC_LABEL = '最近同步';
export const SNAPSHOT_LABEL = '库文件快照';
export const PICK_DIR_TEXT = '选择目录';
export const PICK_DIR_UNSUPPORTED = '当前环境不支持目录选择';
export const DIR_UPDATED = '同步地址已更新';
export const EMPTY_TEXT = '尚未同步';
export const NOT_CONFIGURED_TEXT = '未设置';
export const NO_REMOTE_DIR_HINT = '尚未选择云盘目录，选择后才能推送或拉取';
export const CANCEL_TEXT = '取消';

/** 操作按钮文案 */
export const PUSH_TEXT = '推送到云盘';
export const PULL_TEXT = '从云盘拉取';

/** 弹窗标题 */
export const PUSH_MODAL_TITLE = '推送到云盘';
export const PULL_MODAL_TITLE = '从云盘拉取';

/** 弹窗字段标签 */
export const LOCAL_DB_TIME_LABEL = '本机数据库';
export const REMOTE_SNAPSHOT_TIME_LABEL = '云盘最新快照';
export const SNAPSHOT_LIST_LABEL = '云盘快照';
export const NEW_SNAPSHOT_LABEL = '本次推送生成';
export const NEWER_TAG = '较新';
export const CHANGED_TAG = '有改动';
export const NEW_TAG = '新增';
export const PRUNE_TAG = '将清理';
export const PULL_TARGET_TAG = '将恢复';

/** 弹窗标题问号：一句话说明操作影响 */
export const PUSH_HINT = `同步本机数据到云盘并新增快照，云盘保留最近 ${SNAPSHOT_KEEP} 份；本机数据不会改动`;
export const PULL_HINT =
  '用云盘最新快照替换本机数据，本机多出的文件会被删除；工作区登记也在库中，会被一并覆盖；替换前自动备份本机数据库';

/** 提示与警告 */
export const PUSH_REMOTE_NEWER_HINT = '上次同步后其他设备推送过新快照，推送前请确认不需要先拉取';
export const PULL_LOCAL_NEWER_HINT = '上次同步后本机数据有改动，拉取会覆盖这些改动（含工作区登记）';
export const PUSH_DIVERGED_HINT =
  '上次同步后本机与云盘都有改动，推送会以本机为准，不会合并云盘的改动';
export const PULL_DIVERGED_HINT = '上次同步后本机与云盘都有改动，拉取会以云盘为准，覆盖本机的改动';

/** 确认按钮被禁用时的悬浮原因 */
export const DISABLED_REMOTE_MISSING = '云盘目录在本地不可用，请确认云盘已联网同步，或重新选择目录';
export const DISABLED_NO_SOURCE = '云盘上没有可拉取的快照';

/** 方向标签文案，键与后端枚举一致 */
export const DIRECTION_TEXT = { push: '推送', pull: '拉取' } as const;
