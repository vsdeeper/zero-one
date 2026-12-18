//! 开机自启壳层：按 settings.json 的 startup.autostart 同步系统自启登记。

use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

/// 按偏好同步系统自启登记；debug 构建跳过，避免把开发版 exe 写进系统自启项
pub fn apply(app: &AppHandle, enabled: bool) {
    if cfg!(debug_assertions) {
        return;
    }
    let launcher = app.autolaunch();
    // 状态一致时不写，减少注册表写入
    if launcher.is_enabled().ok() == Some(enabled) {
        return;
    }
    let result = if enabled {
        launcher.enable()
    } else {
        launcher.disable()
    };
    if let Err(err) = result {
        tracing::warn!("同步开机自启失败: {err}");
    }
}
