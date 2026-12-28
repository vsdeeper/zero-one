import { App, Badge, Button, Card, Flex, Tag, Typography } from 'antd';
import { CloudDownloadOutlined, CloudUploadOutlined } from '@ant-design/icons';
import { open } from '@tauri-apps/plugin-dialog';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { toErrorMessage } from '@/lib/api';
import { formatDateTime } from '@/utils/datetime';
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
  const lastDirection = data?.lastDirection;
  const lastStatus = data?.lastStatus;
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
    <>
      <Card
        className={styles.card}
        loading={syncData.isLoading}
        title={CARD_TITLE}
        extra={submitting ? <Badge status="processing" text="同步中" /> : null}
      >
        <Flex vertical gap="var(--app-margin-sm)">
          <Flex align="center" gap="var(--app-margin-xs)">
            <Typography.Text type="secondary" className={styles.label}>
              {REMOTE_DIR_LABEL}
            </Typography.Text>
            <Typography.Text className={styles.value} ellipsis={{ tooltip: data?.remoteDataDir }}>
              {data?.remoteDataDir || NOT_CONFIGURED_TEXT}
            </Typography.Text>
            <Button type="link" size="small" onClick={handlePickDirectory}>
              {PICK_DIR_TEXT}
            </Button>
          </Flex>

          {data && !remoteConfigured ? (
            <Typography.Text type="secondary">{NO_REMOTE_DIR_HINT}</Typography.Text>
          ) : null}

          <Flex align="center" gap="var(--app-margin-xs)">
            <Typography.Text type="secondary" className={styles.label}>
              {LAST_SYNC_LABEL}
            </Typography.Text>
            {lastDirection && lastStatus ? (
              <Flex align="center" gap="var(--app-margin-xs)" wrap>
                <Tag>{DIRECTION_TEXT[lastDirection]}</Tag>
                <Badge
                  status={lastStatus === 'success' ? 'success' : 'error'}
                  text={lastStatus === 'success' ? '成功' : '失败'}
                />
                {data?.lastSyncedAt != null ? (
                  <Typography.Text type="secondary">
                    {formatDateTime(data.lastSyncedAt)}
                  </Typography.Text>
                ) : null}
              </Flex>
            ) : (
              <Typography.Text type="secondary">{EMPTY_TEXT}</Typography.Text>
            )}
          </Flex>

          {data?.snapshotName ? (
            <Flex align="center" gap="var(--app-margin-xs)">
              <Typography.Text type="secondary" className={styles.label}>
                {SNAPSHOT_LABEL}
              </Typography.Text>
              <Typography.Text className={styles.value} ellipsis={{ tooltip: data.snapshotName }}>
                {formatSnapshotTime(data.snapshotName)}
              </Typography.Text>
            </Flex>
          ) : null}

          {data?.errorMessage ? (
            <Typography.Text type="danger">{data.errorMessage}</Typography.Text>
          ) : null}

          <Flex gap="var(--app-margin-sm)" justify="end">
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
          </Flex>
        </Flex>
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
    </>
  );
}
