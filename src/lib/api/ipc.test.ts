import { beforeEach, describe, expect, it, vi } from 'vitest';

const { invokeMock } = vi.hoisted(() => ({ invokeMock: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

// 直接以文本引入后端注册表，避免测试依赖 Node fs，也避免前后端命令名各写一份
import libRs from '../../../src-tauri/src/lib.rs?raw';
import { call, Command, IpcError, toErrorMessage } from './ipc';

/** 从 generate_handler! 中提取后端命令名 */
function backendCommands(source: string): string[] {
  const start = source.indexOf('generate_handler![');
  const end = source.indexOf(']', start);
  return source
    .slice(start + 'generate_handler!['.length, end)
    .split(',')
    .map((name) => name.trim())
    .filter(Boolean);
}

describe('ipc', () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it('转发命令名与参数', async () => {
    invokeMock.mockResolvedValueOnce('connected');
    await expect(call<string>(Command.DbStatus)).resolves.toBe('connected');
    expect(invokeMock).toHaveBeenCalledWith('db_status', undefined);
  });

  it('命令名登记表与后端 generate_handler! 完全一致', () => {
    expect(new Set(backendCommands(libRs))).toEqual(new Set(Object.values(Command)));
  });

  it('把后端的 { code, message } 归一为可读错误', async () => {
    invokeMock.mockRejectedValueOnce({
      code: 'sync',
      message: '同步错误: 云盘目录不存在',
    });
    await expect(call(Command.SyncPush)).rejects.toThrow('云盘目录不存在');
  });

  it('透传后端错误码，界面可按 code 分支', async () => {
    invokeMock.mockRejectedValueOnce({
      code: 'db_unavailable',
      message: '数据库当前不可用，请稍后重试',
    });
    const error = await call(Command.DbStatus).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(IpcError);
    expect(error).toMatchObject({
      code: 'db_unavailable',
      message: '数据库当前不可用，请稍后重试',
    });
  });

  it('非结构化错误的 code 为 null', async () => {
    invokeMock.mockRejectedValueOnce('invalid args `remoteDataDir` for command `set_sync_config`');
    const error = await call(Command.SetSyncConfig).catch((e: unknown) => e);
    expect(error).toBeInstanceOf(IpcError);
    expect((error as IpcError).code).toBeNull();
  });

  it('兼容字符串错误与 Error 实例', () => {
    expect(toErrorMessage('直接字符串')).toBe('直接字符串');
    expect(toErrorMessage(new Error('实例错误'))).toBe('实例错误');
    expect(toErrorMessage({ code: 'sync' })).toBe('[object Object]');
  });
});
