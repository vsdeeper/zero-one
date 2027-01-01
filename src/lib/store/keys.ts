import {
  HOTKEYS_SETTINGS_KEY,
  STARTUP_SETTINGS_KEY,
  TOOLS_SETTINGS_KEY,
} from '@/constants/generated/settingsConstants';

/**
 * settings.json 顶层键，与设置弹窗分组一一对应。
 * startup / tools / hotkeys 会被 Rust 启动时读取，键名由 cargo test 从 Rust 生成。
 */
export const SETTINGS_KEYS = {
  appearance: 'appearance',
  startup: STARTUP_SETTINGS_KEY,
  tools: TOOLS_SETTINGS_KEY,
  hotkeys: HOTKEYS_SETTINGS_KEY,
  /** 模型供应商元数据（不含 API Key）；仅前端读写 */
  providers: 'providers',
  /** 侧栏当前选中：工作台或对话 */
  layout: 'layout',
} as const;
