import type { ThemeConfig } from 'antd';

/**
 * 组件级 Token 覆盖
 * 按需取消注释并修改对应的值
 */
export const componentTokens: ThemeConfig['components'] = {
  Layout: {
    // 主内容区背景显式设回基础色，避免被 colorBgLayout 染灰
    bodyBg: 'var(--app-color-bg-base)',
    headerBg: 'transparent',
    siderBg: 'var(--app-color-bg-layout)',
    headerHeight: 40,
    headerPadding: '0 24px',
  },
  Button: {
    // 去掉按钮投影，扁平风格与整体更协调
    primaryShadow: 'none',
    defaultShadow: 'none',
    dangerShadow: 'none',
    contentFontSizeSM: 12,
  },
  // 小号控件默认跟正文 14，这里改成与全局小号字号一致
  Input: {
    inputFontSizeSM: 12,
  },
  InputNumber: {
    inputFontSizeSM: 12,
  },
  DatePicker: {
    inputFontSizeSM: 12,
  },
  Mentions: {
    inputFontSizeSM: 12,
  },
  Pagination: {
    // 公开类型未声明该字段，运行时仍用它生成小号跳页输入字号
    inputFontSizeSM: 12,
  } as NonNullable<ThemeConfig['components']>['Pagination'],
  Card: {
    headerFontSizeSM: 12,
  },
  Tabs: {
    titleFontSizeSM: 12,
  },
  Table: {
    cellFontSizeSM: 12,
  },
  Avatar: {
    textFontSizeSM: 12,
    iconFontSizeSM: 12,
  },
};
