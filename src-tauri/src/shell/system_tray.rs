//! 系统托盘壳层接线：图标生命周期、关闭到托盘、启动显隐、取色菜单项。

use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Window, WindowEvent};

use super::color_picker;
use crate::app_info::APP_NAME;
use crate::dto::startup::StartupPrefsDto;
use crate::error::{AppError, AppResult};

const MENU_SHOW: &str = "tray-show";
const MENU_COLOR_PICK: &str = "tray-color-pick";
const MENU_QUIT: &str = "tray-quit";
/// 固定托盘 id，按 id 查资源表判重，避免重复创建出双图标
const TRAY_ID: &str = "main-tray";

/// 托盘运行时状态：当前偏好 + 本地图标句柄 + 是否显示取色项
pub struct TrayState {
    prefs: Mutex<StartupPrefsDto>,
    icon: Mutex<Option<TrayIcon>>,
    color_pick_visible: Mutex<bool>,
}

impl TrayState {
    pub fn new(prefs: StartupPrefsDto) -> Self {
        Self {
            prefs: Mutex::new(prefs),
            icon: Mutex::new(None),
            color_pick_visible: Mutex::new(false),
        }
    }

    pub fn prefs(&self) -> StartupPrefsDto {
        *self
            .prefs
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// 启动时挂载状态、建托盘，并决定是否显示主窗口
pub fn init(app: &AppHandle, prefs: StartupPrefsDto) -> AppResult<()> {
    let start_in_tray = prefs.start_in_tray;
    app.manage(TrayState::new(prefs));
    // 菜单事件挂一次即可；若挂在每次 build 上会向全局 listener 列表累加
    app.on_menu_event(|app, event| match event.id().as_ref() {
        MENU_SHOW => show_main_window(app),
        MENU_COLOR_PICK => {
            let handle = app.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let _ = color_picker::start_pick(&handle);
            });
        }
        MENU_QUIT => quit_app(app),
        _ => {}
    });
    ensure_tray(app)?;
    // visible:false 启动；静默启动时保持隐藏，只留托盘入口
    if !start_in_tray {
        show_main_window(app);
    }
    Ok(())
}

/// 应用新偏好：只更新内存，关闭行为与下次启动显隐据此判断
pub fn apply_prefs(app: &AppHandle, prefs: StartupPrefsDto) -> AppResult<()> {
    let state = app.state::<TrayState>();
    let mut guard = state
        .prefs
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = prefs;
    Ok(())
}

/// 按屏幕取色开关重建托盘菜单（显示或隐藏「拾取颜色」）
pub fn set_color_pick_visible(app: &AppHandle, visible: bool) -> AppResult<()> {
    let state = app.state::<TrayState>();
    {
        let mut guard = state
            .color_pick_visible
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = visible;
    }
    refresh_menu(app)
}

/// 关闭请求：开启关闭到托盘时拦截并隐藏，否则走默认关闭
pub fn handle_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else {
        return;
    };
    let Some(state) = window.try_state::<TrayState>() else {
        return;
    };
    let prefs = state.prefs();
    if prefs.close_to_tray {
        api.prevent_close();
        let _ = window.hide();
    }
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // 先恢复几何再 show，避免先闪默认 1200×800 再跳到记忆位置
        #[cfg(desktop)]
        {
            use tauri_plugin_window_state::{StateFlags, WindowExt};
            let _ = window
                .restore_state(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED);
        }
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn ensure_tray(app: &AppHandle) -> AppResult<()> {
    let state = app.state::<TrayState>();
    let mut icon = state
        .icon
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if icon.is_some() || app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    *icon = Some(build_tray(app)?);
    Ok(())
}

fn refresh_menu(app: &AppHandle) -> AppResult<()> {
    let state = app.state::<TrayState>();
    let menu = build_menu(app)?;
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        tray.set_menu(Some(menu))
            .map_err(|err| AppError::Config(err.to_string()))?;
        return Ok(());
    }
    let icon = state
        .icon
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(tray) = icon.as_ref() {
        tray.set_menu(Some(menu))
            .map_err(|err| AppError::Config(err.to_string()))?;
    }
    Ok(())
}

fn color_pick_visible(app: &AppHandle) -> bool {
    let Some(state) = app.try_state::<TrayState>() else {
        return false;
    };
    let visible = *state
        .color_pick_visible
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    visible
}

fn build_menu(app: &AppHandle) -> AppResult<Menu<tauri::Wry>> {
    let show_item = MenuItem::with_id(app, MENU_SHOW, "显示主窗口", true, None::<&str>)
        .map_err(|err| AppError::Config(err.to_string()))?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, "退出", true, None::<&str>)
        .map_err(|err| AppError::Config(err.to_string()))?;

    if color_pick_visible(app) {
        let pick_item = MenuItem::with_id(app, MENU_COLOR_PICK, "拾取颜色", true, None::<&str>)
            .map_err(|err| AppError::Config(err.to_string()))?;
        let separator =
            PredefinedMenuItem::separator(app).map_err(|err| AppError::Config(err.to_string()))?;
        Menu::with_items(app, &[&show_item, &pick_item, &separator, &quit_item])
            .map_err(|err| AppError::Config(err.to_string()))
    } else {
        Menu::with_items(app, &[&show_item, &quit_item])
            .map_err(|err| AppError::Config(err.to_string()))
    }
}

fn build_tray(app: &AppHandle) -> AppResult<TrayIcon> {
    let menu = build_menu(app)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip(APP_NAME)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder
        .build(app)
        .map_err(|err| AppError::Config(err.to_string()))
}

/// 同步进行中的退出由 lib.rs 的 ExitRequested 处理统一等待
fn quit_app(app: &AppHandle) {
    app.exit(0);
}
