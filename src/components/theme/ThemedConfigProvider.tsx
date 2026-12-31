import { XProvider } from '@ant-design/x';
import zhCNX from '@ant-design/x/locale/zh_CN';
import { App } from 'antd';
import zhCN from 'antd/locale/zh_CN';
import { appTheme, darkTheme } from '@/lib/design-tokens';
import { useThemeMode } from './theme-context';
import type { ThemedConfigProviderProps } from './types';

/**
 * 把主题模式接入 XProvider（覆盖 antd ConfigProvider），并包一层 App 让 message/modal 跟随主题。
 * 切换 algorithm 时 antd 在 :root 重新输出 --app-* cssVar，整体自动换肤。
 */
export default function ThemedConfigProvider({ children }: ThemedConfigProviderProps) {
  const { mode } = useThemeMode();
  return (
    <XProvider
      locale={{ ...zhCNX, ...zhCN }}
      theme={mode === 'dark' ? darkTheme : appTheme}
      modal={{ centered: true }}
      // 按钮默认继承 App 行高，小号 12px 字的行盒会偏高
      button={{ styles: { root: { lineHeight: 1 } } }}
    >
      <App style={{ height: '100%' }}>{children}</App>
    </XProvider>
  );
}
