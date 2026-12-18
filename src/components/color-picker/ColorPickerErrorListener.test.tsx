import { act, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@tests/render';

const { listenMock, consumeErrorMock, prefsMock } = vi.hoisted(() => ({
  listenMock: vi.fn(),
  consumeErrorMock: vi.fn(),
  prefsMock: vi.fn(),
}));

vi.mock('@tauri-apps/api/event', () => ({ listen: listenMock }));
vi.mock('./store', () => ({ consumeColorPickerHydrateError: consumeErrorMock }));
vi.mock('./use-color-picker-prefs', () => ({ useColorPickerPrefs: prefsMock }));

import ColorPickerErrorListener from './ColorPickerErrorListener';
import { COLOR_PICKER_ERROR_EVENT } from './constants';

type Handler = (event: { payload: unknown }) => void;

/** 让 listen 立即成功，并暴露注册的处理函数与取消监听桩 */
function mockListenSuccess() {
  const unlisten = vi.fn();
  let handler: Handler = () => {};
  listenMock.mockImplementation(async (_event: string, callback: Handler) => {
    handler = callback;
    return unlisten;
  });
  return { unlisten, emit: (payload: unknown) => handler({ payload }) };
}

describe('ColorPickerErrorListener', () => {
  beforeEach(() => {
    listenMock.mockReset();
    consumeErrorMock.mockReset();
    prefsMock.mockReset();
    prefsMock.mockReturnValue({ hydrated: true });
    consumeErrorMock.mockReturnValue(null);
  });

  it('监听取色错误事件，收到文本时弹出错误提示', async () => {
    const { emit } = mockListenSuccess();
    renderWithProviders(<ColorPickerErrorListener />);

    await vi.waitFor(() => expect(listenMock).toHaveBeenCalled());
    expect(listenMock.mock.calls[0][0]).toBe(COLOR_PICKER_ERROR_EVENT);
    act(() => emit('取色失败：快捷键被占用'));

    expect(await screen.findByText('取色失败：快捷键被占用')).toBeInTheDocument();
  });

  it('忽略空文本与非字符串载荷', async () => {
    const { emit } = mockListenSuccess();
    renderWithProviders(<ColorPickerErrorListener />);
    await vi.waitFor(() => expect(listenMock).toHaveBeenCalled());

    act(() => {
      emit('');
      emit(42);
      emit(null);
    });

    expect(document.querySelector('.ant-message-notice')).toBeNull();
  });

  it('启动时快捷键注册失败，水合完成后提示一次', async () => {
    mockListenSuccess();
    consumeErrorMock.mockReturnValue('快捷键注册失败');
    renderWithProviders(<ColorPickerErrorListener />);

    expect(await screen.findByText('快捷键注册失败')).toBeInTheDocument();
    expect(consumeErrorMock).toHaveBeenCalledTimes(1);
  });

  it('尚未水合时不读取启动错误', async () => {
    mockListenSuccess();
    prefsMock.mockReturnValue({ hydrated: false });
    renderWithProviders(<ColorPickerErrorListener />);
    await vi.waitFor(() => expect(listenMock).toHaveBeenCalled());

    expect(consumeErrorMock).not.toHaveBeenCalled();
  });

  it('卸载时取消监听', async () => {
    const { unlisten } = mockListenSuccess();
    const { unmount } = renderWithProviders(<ColorPickerErrorListener />);
    await vi.waitFor(() => expect(listenMock).toHaveBeenCalled());
    // 等 then 回调把 unlisten 存下来
    await act(async () => {});

    unmount();

    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('监听注册完成前就卸载：注册成功后立即取消，不泄漏监听', async () => {
    const unlisten = vi.fn();
    let resolveListen: (fn: () => void) => void = () => {};
    listenMock.mockReturnValue(
      new Promise<() => void>((resolve) => {
        resolveListen = resolve;
      }),
    );
    const { unmount } = renderWithProviders(<ColorPickerErrorListener />);

    unmount();
    await act(async () => resolveListen(unlisten));

    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('非 Tauri 环境 listen 失败时静默忽略', async () => {
    listenMock.mockRejectedValue(new Error('no tauri'));

    expect(() => renderWithProviders(<ColorPickerErrorListener />)).not.toThrow();
    await act(async () => {});
    expect(document.querySelector('.ant-message-notice')).toBeNull();
  });
});
