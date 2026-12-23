import { useCallback, useEffect, useState } from 'react';
import { App } from 'antd';
import { open } from '@tauri-apps/plugin-dialog';
import {
  addWorkspace,
  listWorkspaces,
  relocateWorkspace,
  removeWorkspace,
  toErrorMessage,
  type WorkspaceDto,
} from '@/lib/api';

/** 聊天页的工作区列表与选择；默认选中默认工作区 */
export function useWorkspaces(onSelect: (id: string | undefined) => void) {
  const { message } = App.useApp();
  const [workspaces, setWorkspaces] = useState<WorkspaceDto[]>([]);
  const [selectedId, setSelectedId] = useState<string>();

  const choose = useCallback(
    (id: string | undefined) => {
      setSelectedId(id);
      onSelect(id);
    },
    [onSelect],
  );

  const reload = useCallback(async () => {
    try {
      const list = await listWorkspaces();
      setWorkspaces(list);
      return list;
    } catch (error) {
      message.error(toErrorMessage(error));
      return null;
    }
  }, [message]);

  useEffect(() => {
    let active = true;
    void listWorkspaces()
      .then((list) => {
        if (!active) return;
        setWorkspaces(list);
        const initial = list.find((item) => item.kind === 'default') ?? list[0];
        choose(initial?.id);
      })
      .catch((error: unknown) => {
        if (active) message.error(toErrorMessage(error));
      });
    return () => {
      active = false;
    };
  }, [choose, message]);

  const pickDirectory = async (title: string): Promise<string | undefined> => {
    try {
      const picked = await open({ directory: true, multiple: false, title });
      return typeof picked === 'string' ? picked : undefined;
    } catch (error) {
      message.error(toErrorMessage(error));
      return undefined;
    }
  };

  const add = async () => {
    const path = await pickDirectory('选择要添加的工作区目录');
    if (!path) return;
    try {
      const added = await addWorkspace(path);
      await reload();
      choose(added.id);
      message.success(`已添加工作区 ${added.name}`);
    } catch (error) {
      message.error(toErrorMessage(error));
    }
  };

  const relocate = async (id: string) => {
    const path = await pickDirectory('重新指定工作区路径');
    if (!path) return;
    try {
      await relocateWorkspace(id, path);
      await reload();
      message.success('已重新指定工作区路径');
    } catch (error) {
      message.error(toErrorMessage(error));
    }
  };

  const remove = async (id: string) => {
    try {
      await removeWorkspace(id);
      const list = await reload();
      if (!list) return;
      if (selectedId === id) {
        const fallback = list.find((item) => item.kind === 'default') ?? list[0];
        choose(fallback?.id);
      }
    } catch (error) {
      message.error(toErrorMessage(error));
    }
  };

  const selected = workspaces.find((item) => item.id === selectedId);

  return { workspaces, selectedId, selected, choose, add, relocate, remove, reload };
}
