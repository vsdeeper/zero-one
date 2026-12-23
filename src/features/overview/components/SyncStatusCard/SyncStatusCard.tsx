import { App, Badge, Button, Card, Tag, Typography } from 'antd';
import { CloudDownloadOutlined, CloudUploadOutlined } from '@ant-design/icons';
import { open } from '@tauri-apps/plugin-dialog';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { toErrorMessage } from '@/lib/api';
import { formatRelativeTime } from '@/utils/datetime';
import { usePullSync, usePushSync, useSaveSyncConfig } from './hooks/use-sync-actions';
import { useSyncData } from './hooks/use-sync-data';
import { syncPreviewQueryKey, useSyncPreview } from './hooks/use-sync-preview';
import {
  CARD_TITLE,
  DIRECTION_TEXT,
  DIR_UPDATED,
  EMPTY_TEXT,
  LAST_SYNC_LABEL,
  NO_REMOTE_DIR_HINT,
  NOT_CONFIGURED_TEXT,
  PICK_DIR_TEXT,
  PICK_DIR_UNSUPPORTED,
  PULL_TEXT,
  PUSH_TEXT,
  REMOTE_DIR_LABEL,
  SNAPSHOT_LABEL,
} from './constants';
import SyncConfirmModal from './SyncConfirmModal';
import styles from './SyncStatusCard.module.css';
import type { ModalDirection } from './types';
import { formatSnapshotTime } from './utils';

/** 工作台数据同步卡片：云盘目录配置 + 最近同步状态 + 推送/拉取，卡片内闭环 */
export default function SyncStatusCard() {
  const { message } = App.useApp();
  const queryClient = useQueryClient();
  const syncData = useSyncData();
  const saveConfig = useSaveSyncConfig();
  const push = usePushSync();
  const pull = usePullSync();

  const [modalDirection, setModalDirection] = useState<ModalDirection | null>(null);
  const preview = useSyncPreview(Boolean(modalDirection));

  const data = syncData.data;
  const remoteConfigured = Boolean(data?.remoteDataDir);
  const hasLastSync = Boolean(data?.lastDirection && data?.lastStatus);
  const submitting = push.isPending || pull.isPending;

  // 目录只能通过系统选择框挑选，选完立即落盘
  const handlePickDirectory = async () => {
    try {
      const picked = await open({
        directory: true,
        multiple: false,
        defaultPath: data?.remoteDataDir || undefined,
      });
      if (typeof picked !== 'string') return;
      saveConfig.mutate(picked, {
        onSuccess: () => message.success(DIR_UPDATED),
        onError: (error) => message.error(toErrorMessage(error)),
      });
    } catch {
      message.error(PICK_DIR_UNSUPPORTED);
    }
  };

  const notifyError = (error: unknown) => message.error(toErrorMessage(error));

  const closeModal = () => {
    if (!submitting) setModalDirection(null);
  };

  // 确认后执行对应同步，成功关闭弹窗并刷新预览；失败保留弹窗并提示
  const handleConfirm = () => {
    const options = {
      onSuccess: () => {
        setModalDirection(null);
        void queryClient.invalidateQueries({ queryKey: syncPreviewQueryKey });
      },
      onError: notifyError,
    };
    if (modalDirection === 'push') {
      push.mutate(undefined, options);
    } else if (modalDirection === 'pull') {
      pull.mutate(undefined, options);
    }
  };

  return (
    <section className={styles.section}>
      <Card loading={syncData.isLoading}>
        <div className={styles.header}>
          <Typography.Text strong>{CARD_TITLE}</Typography.Text>
          {submitting ? <Badge status="processing" text="同步中" /> : null}
        </div>

        <div className={styles.row}>
          <span className={styles.label}>{REMOTE_DIR_LABEL}</span>
          <Typography.Text className={styles.value} ellipsis={{ tooltip: data?.remoteDataDir }}>
            {data?.remoteDataDir || NOT_CONFIGURED_TEXT}
          </Typography.Text>
          <Button type="link" size="small" onClick={handlePickDirectory}>
            {PICK_DIR_TEXT}
          </Button>
        </div>

        {data && !remoteConfigured ? (
          <Typography.Paragraph type="secondary" className={styles.hint}>
            {NO_REMOTE_DIR_HINT}
          </Typography.Paragraph>
        ) : null}

        <div className={styles.row}>
          <span className={styles.label}>{LAST_SYNC_LABEL}</span>
          {hasLastSync ? (
            <span className={styles.syncInfo}>
              <Tag>{DIRECTION_TEXT[data!.lastDirection!]}</Tag>
              <Badge
                status={data!.lastStatus === 'success' ? 'success' : 'error'}
                text={data!.lastStatus === 'success' ? '成功' : '失败'}
              />
              {data!.lastSyncedAt ? (
                <span className={styles.time}>{formatRelativeTime(data!.lastSyncedAt)}</span>
              ) : null}
            </span>
          ) : (
            <Typography.Text type="secondary">{EMPTY_TEXT}</Typography.Text>
          )}
        </div>

        {data?.snapshotName ? (
          <div className={styles.row}>
            <span className={styles.label}>{SNAPSHOT_LABEL}</span>
            <Typography.Text className={styles.value} ellipsis={{ tooltip: data.snapshotName }}>
              {formatSnapshotTime(data.snapshotName)}
            </Typography.Text>
          </div>
        ) : null}

        {data?.errorMessage ? (
          <Typography.Paragraph type="danger" className={styles.error}>
            {data.errorMessage}
          </Typography.Paragraph>
        ) : null}

        <div className={styles.actions}>
          <Button
            type="primary"
            icon={<CloudUploadOutlined />}
            loading={push.isPending}
            disabled={!remoteConfigured || pull.isPending}
            onClick={() => setModalDirection('push')}
          >
            {PUSH_TEXT}
          </Button>
          <Button
            danger
            icon={<CloudDownloadOutlined />}
            loading={pull.isPending}
            disabled={!remoteConfigured || push.isPending}
            onClick={() => setModalDirection('pull')}
          >
            {PULL_TEXT}
          </Button>
        </div>
      </Card>

      <SyncConfirmModal
        open={Boolean(modalDirection)}
        direction={modalDirection ?? 'push'}
        preview={preview.data}
        loading={preview.isLoading}
        submitting={submitting}
        onCancel={closeModal}
        onConfirm={handleConfirm}
      />
    </section>
  );
}
