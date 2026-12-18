use tauri::AppHandle;

use crate::dto::startup::StartupPrefsDto;
use crate::error::AppResult;
use crate::shell::{autostart, system_tray};

/// 应用启动与关闭偏好（关闭行为与启动显隐的内存状态、系统自启登记）
#[tauri::command]
pub fn apply_startup_prefs(app: AppHandle, prefs: StartupPrefsDto) -> AppResult<()> {
    system_tray::apply_prefs(&app, prefs)?;
    autostart::apply(&app, prefs.autostart);
    Ok(())
}
