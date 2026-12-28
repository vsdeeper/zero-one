import type { ThemeConfig } from 'antd';

/** logo 品牌黑 */
const BRAND_INK = '#0A0A0A';
/**
 * 主色：logo 品牌青 #59DAC6 同色相（171°）提饱和、降明度，亮青配白字对比度不足；
 * HSV 明度不能再低，antd 色板浅阶只在主色明度上递增，低于约 0.72 派生的浅底会发灰
 */
const BRAND_PRIMARY = '#13C2A8';
/** 暗色主色：同色相降明度，原主色在深底上实心块过亮；暗色色板与背景混合派生，不受上面的明度下限约束 */
const BRAND_PRIMARY_DARK = '#0E9F8A';

/**
 * 全局主题 Token（种子 + 别名级别）
 * 改这里即可影响整个应用的视觉风格
 *
 * @see https://ant.design/docs/react/customize-theme-cn#token
 */
export const seedTokens = {
  // ===== 品牌色 =====
  colorPrimary: BRAND_PRIMARY,

  // ===== 语义色 =====
  // 偏蓝的绿，避免默认黄绿与品牌青并排时色调打架
  colorSuccess: '#22C55E',
  colorWarning: '#faad14',
  colorError: '#ff4d4f',
  colorInfo: BRAND_PRIMARY,

  // ===== 背景 / 前景（生成 --app-color-bg-base / --app-color-text-base 等）=====
  colorBgBase: '#ffffff',
  colorTextBase: BRAND_INK,
  colorBgLayout: '#f9fafb',

  // ===== 圆角 =====
  borderRadius: 6,

  // ===== 字号 / 字体 =====
  fontSize: 14,
  fontFamily:
    "-apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Helvetica Neue', Arial, 'Noto Sans', sans-serif",

  // ===== 控件尺寸 =====
  controlHeight: 32,
  sizeUnit: 4,
  sizeStep: 4,

  // ===== 动效 =====
  motion: true,
} satisfies ThemeConfig['token'];

/**
 * 暗色种子 Token
 * 覆盖极性反转的背景/前景种子色与压暗的主色，其余复用 light，别名 token 由 darkAlgorithm 派生
 */
export const darkSeedTokens = {
  ...seedTokens,
  colorPrimary: BRAND_PRIMARY_DARK,
  colorInfo: BRAND_PRIMARY_DARK,
  // 略亮于侧栏 BRAND_INK，内容区与侧栏保留层次
  colorBgBase: '#121212',
  colorTextBase: '#ffffff',
  colorBgLayout: BRAND_INK,
} satisfies ThemeConfig['token'];
