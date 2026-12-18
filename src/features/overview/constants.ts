import {
  BgColorsOutlined,
  CalendarOutlined,
  DatabaseOutlined,
  FolderOutlined,
  HddOutlined,
  ThunderboltOutlined,
} from '@ant-design/icons';
import { APP_NAME } from '@/constants/app';
import type { FeatureCardItem, StatItem } from './types';

/** 工作台特性卡片 */
export const FEATURE_CARDS: FeatureCardItem[] = [
  {
    key: 'rust',
    title: 'Rust 后端',
    description: '分层清晰，经 IPC 与前端通信',
    Icon: ThunderboltOutlined,
  },
  {
    key: 'sqlite',
    title: 'SQLite 存储',
    description: '嵌入式 WAL 模式，零外部服务',
    Icon: DatabaseOutlined,
  },
  {
    key: 'theme',
    title: '主题切换',
    description: '支持浅色、深色与跟随系统',
    Icon: BgColorsOutlined,
  },
];

/** 统计数据 */
export const STATS_ITEMS: StatItem[] = [
  { key: 'count', label: '条目总数', value: '128', Icon: FolderOutlined },
  { key: 'storage', label: '存储占用', value: '2.4 MB', Icon: HddOutlined },
  { key: 'days', label: '运行天数', value: '365 天', Icon: CalendarOutlined },
];

/** 工作台欢迎语 */
export const WELCOME_TEXT = `欢迎使用 ${APP_NAME}，这是一个基于 Tauri 与 Rust 构建的桌面应用。`;

/** 统计区标题 */
export const STATS_TITLE = '统计数据';
