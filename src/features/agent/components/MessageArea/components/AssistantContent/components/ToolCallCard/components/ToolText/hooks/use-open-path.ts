import { App } from 'antd';
import { useCallback } from 'react';
import { openPath, toErrorMessage } from '@/lib/api';

/** 点击路径时交给系统默认程序打开，失败时提示原因 */
export function useOpenPath() {
  const { message } = App.useApp();

  return useCallback(
    async (path: string, workspaceRoot: string) => {
      try {
        await openPath(path, workspaceRoot);
      } catch (error) {
        message.error(toErrorMessage(error));
      }
    },
    [message],
  );
}
