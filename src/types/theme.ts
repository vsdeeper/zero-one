/** 用户主题偏好：system 跟随系统明暗 */
export type ThemeMode = 'light' | 'dark' | 'system';

/** 实际生效主题，始终 light|dark */
export type ResolvedThemeMode = 'light' | 'dark';

/** 系统标题栏配色，颜色为 #RRGGBB */
export type TitleBarColors = {
  caption: string;
  text: string;
};
