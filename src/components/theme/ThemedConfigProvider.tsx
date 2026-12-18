import type { ReactNode } from 'react';
import { App, ConfigProvider } from 'antd';
import zhCN from 'antd/locale/zh_CN';
import { appTheme, darkTheme } from '@/lib/design-tokens';
import { useThemeMode } from './theme-context';

/**
 * 把主题模式接入 antd ConfigProvider，并包一层 App 让 message/modal 跟随主题。
 * 切换 algorithm 时 antd 在 :root 重新输出 --app-* cssVar，整体自动换肤。
 */
export default function ThemedConfigProvider({ children }: { children: ReactNode }) {
  const { mode } = useThemeMode();
  return (
    <ConfigProvider
      locale={zhCN}
      theme={mode === 'dark' ? darkTheme : appTheme}
      modal={{ centered: true }}
    >
      <App style={{ height: '100%' }}>{children}</App>
    </ConfigProvider>
  );
}
