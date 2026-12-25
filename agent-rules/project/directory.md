---
description: 新增、搬迁或判断后端模块落点时读取
paths:
  - 'src-tauri/**'
---

# 后端目录

```
docs/                     非全平台能力说明（集中在 应用平台差异说明.md）
src-tauri/src/            Rust 后端源码
  commands/               Tauri 命令，仅做参数接收与转发
  services/               领域服务：业务编排与校验；sync/ 为同步编排（push/pull/镜像/快照/串行闸门）
  db/                     连接管理、连接池、迁移、库文件只读检查、实体与仓储
  dto/                    跨 IPC 边界 DTO，与 DB 实体解耦（sync / health / startup / tools / hotkeys）
  shell/                  桌面壳层：与 OS / Tauri 插件接线（非领域服务）
    system_tray.rs        系统托盘：图标生命周期、关闭到托盘、启动显隐、取色菜单项
    color_picker.rs       屏幕取色：全局快捷键、Windows 取样与剪贴板（仅 Windows 吸色）
    title_bar.rs          标题栏：仅 Windows 11 经 DWM 设底色/文字色；Win10 保持系统亮/暗；非 Windows no-op；配色来自 `design-tokens` 的 `titleBarColors`
    autostart.rs          开机自启：按设置同步系统自启状态
  app_info.rs             应用级常量（应用名），窗口标题、托盘与前端品牌区共用
  settings.rs             settings.json 只读访问：启动时读取 startup / tools / hotkeys
  http/                   reqwest 客户端封装
  error/ state/           统一错误、托管状态
```
