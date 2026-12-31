import { useCallback, useEffect, useRef, useState } from 'react';
import { App } from 'antd';
import { open } from '@tauri-apps/plugin-dialog';
import { useQuery } from '@tanstack/react-query';
import {
  addWorkspace,
  listWorkspaces,
  relocateWorkspace,
  removeWorkspace,
  toErrorMessage,
} from '@/lib/api';

/** 工作区列表查询键；拉取替换数据库后由全局失效带上刷新 */
export const workspacesQueryKey = ['workspaces'] as const;

/** 外壳上的工作区列表与选择；启动选中由打开接口恢复，点选立刻高亮 */
export function useWorkspaces(onSelect: (id: string | undefined) => void) {
  const { message } = App.useApp();
  const [selectedId, setSelectedId] = useState<string>();
  const query = useQuery({
    queryKey: workspacesQueryKey,
    queryFn: listWorkspaces,
  });
  const workspaces = query.data ?? [];
  const shownError = useRef<unknown>(null);
  const currentId =
    selectedId && workspaces.some((item) => item.id === selectedId) ? selectedId : undefined;

  const choose = useCallback(
    (id: string | undefined) => {
      setSelectedId(id);
      onSelect(id);
    },
    [onSelect],
  );

  /** 启动或拉取后按打开接口返回的工作区恢复列表选中，不再次触发打开 */
  const restore = useCallback((id: string | undefined) => {
    setSelectedId(id);
  }, []);

  useEffect(() => {
    if (!query.error || shownError.current === query.error) return;
    shownError.current = query.error;
    message.error(toErrorMessage(query.error));
  }, [message, query.error]);

  const reload = useCallback(async () => {
    const result = await query.refetch();
    if (result.error) return null;
    return result.data ?? null;
  }, [query]);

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
      if (currentId === id) {
        const fallback = list.find((item) => item.kind === 'default') ?? list[0];
        choose(fallback?.id);
      }
    } catch (error) {
      message.error(toErrorMessage(error));
    }
  };

  const selected = workspaces.find((item) => item.id === currentId);

  return {
    workspaces,
    selectedId: currentId,
    selected,
    choose,
    restore,
    add,
    relocate,
    remove,
    reload,
  };
}
