import { useEffect } from 'react';
import { listen } from '@tauri-apps/api/event';
import { App } from 'antd';
import { COLOR_PICKER_ERROR_EVENT } from './constants';
import { consumeColorPickerHydrateError } from './store';
import { useColorPickerPrefs } from './use-color-picker-prefs';

/** 监听取色失败事件，并在启动快捷键注册失败时提示一次 */
export default function ColorPickerErrorListener() {
  const { message } = App.useApp();
  const { hydrated } = useColorPickerPrefs();

  useEffect(() => {
    if (!hydrated) return;
    const error = consumeColorPickerHydrateError();
    if (error) {
      message.error(error);
    }
  }, [hydrated, message]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    void listen<string>(COLOR_PICKER_ERROR_EVENT, (event) => {
      if (typeof event.payload === 'string' && event.payload) {
        message.error(event.payload);
      }
    })
      .then((fn) => {
        if (cancelled) {
          fn();
          return;
        }
        unlisten = fn;
      })
      .catch(() => {
        // 非 Tauri 环境（单测 / dev:web）忽略
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [message]);

  return null;
}
