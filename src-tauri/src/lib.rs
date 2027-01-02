pub mod app_info;
#[cfg(test)]
mod codegen;
pub mod commands;
pub mod db;
pub mod dto;
pub mod error;
pub mod http;
pub mod services;
pub mod settings;
pub mod shell;
pub mod state;

use commands::agent::{
    agent_answer, agent_approve, agent_cancel, agent_execute_plan, agent_get_plan,
    agent_get_session, agent_get_usage, agent_list_items, agent_open_workspace, agent_start,
    agent_steer, agent_store_generation, agent_subscribe, agent_update_session,
};
use commands::color_picker::{apply_color_picker_prefs, start_color_pick};
use commands::health::db_status;
use commands::path_open::open_path;
use commands::providers::{
    delete_provider_secret, has_provider_secret, list_provider_models, set_provider_secret,
};
use commands::startup::apply_startup_prefs;
use commands::sync::{get_sync_data, set_sync_config, sync_preview, sync_pull, sync_push};
use commands::window::set_title_bar_color;
use commands::workspace::{
    workspace_add, workspace_archive, workspace_git_branch, workspace_list, workspace_relocate,
    workspace_remove,
};
use db::manager::DbManager;
use db::paths::{resolve_paths, USER_DATA_DIR_NAME};
use reqwest::Client;
use state::AppState;
use tauri::{AppHandle, ExitRequestApi, Manager, RunEvent};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    // 单实例必须是第一个注册的插件；否则双开时两个进程各持连接池，并同时操作同一批同步文件
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        // 关闭到托盘后窗口可能已 hide，仅 unminimize/focus 不够
        shell::system_tray::show_main_window(app);
    }));

    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        None,
    ));

    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_global_shortcut::Builder::new().build());

    // 不恢复 VISIBLE，避免与 startInTray / 托盘显隐冲突
    #[cfg(desktop)]
    let builder = builder.plugin(
        tauri_plugin_window_state::Builder::new()
            .with_state_flags(
                tauri_plugin_window_state::StateFlags::SIZE
                    | tauri_plugin_window_state::StateFlags::POSITION
                    | tauri_plugin_window_state::StateFlags::MAXIMIZED,
            )
            .build(),
    );

    builder
        .plugin(tauri_plugin_store::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .on_window_event(|window, event| {
            shell::system_tray::handle_window_event(window, event);
        })
        .setup(|app| {
            init_logging(app);

            // 标题以 app_info 为唯一来源；窗口初始不可见，显示前已设好
            if let Some(window) = app.get_webview_window("main") {
                if let Err(err) = window.set_title(app_info::APP_NAME) {
                    tracing::warn!("设置窗口标题失败: {err}");
                }
            }

            let app_dir = app.path().app_data_dir()?;
            let user_dir = app
                .path()
                .home_dir()
                .map_err(|err| std::io::Error::other(format!("无法定位用户主目录: {err}")))?
                .join(USER_DATA_DIR_NAME);
            let resolved = resolve_paths(&app_dir, &user_dir)?;

            app.manage(shell::color_picker::ColorPickerState::new());

            let startup_prefs = settings::load_startup_prefs(&resolved.app_dir);
            shell::autostart::apply(app.handle(), startup_prefs.autostart);
            if let Err(err) = shell::system_tray::init(app.handle(), startup_prefs) {
                tracing::warn!("系统托盘初始化失败: {err}");
                // 托盘失败时仍要保证主窗口可见，避免 invisible 启动后无入口
                shell::system_tray::show_main_window(app.handle());
            }

            let color_picker_prefs = settings::load_color_picker_apply(&resolved.app_dir);
            if let Err(err) = shell::color_picker::apply_prefs(app.handle(), color_picker_prefs) {
                tracing::warn!("屏幕取色偏好应用失败: {err}");
            }

            let db = DbManager::new(resolved.target.clone());

            let http = http::client::build_http_client().unwrap_or_else(|err| {
                tracing::error!("HTTP 客户端构建失败，使用默认客户端: {err}");
                Client::new()
            });
            let llm_http = http::client::build_llm_http_client().unwrap_or_else(|err| {
                tracing::error!("模型 HTTP 客户端构建失败，使用默认客户端: {err}");
                Client::new()
            });

            app.manage(AppState::new(db, http, llm_http, resolved));

            // 数据库连接放后台，避免阻塞窗口首屏；失败则进入重连循环
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                if let Err(err) = state.db.connect().await {
                    tracing::warn!("启动时数据库未就绪: {err}，进入后台重连");
                    state.db.reconnect_loop().await;
                }
            });
            // 主库就绪后再登记默认工作区；失败时工作区命令会再次尝试
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let state = handle.state::<AppState>();
                if let Err(err) = state.workspaces.list().await {
                    tracing::warn!("启动时工作区登记未就绪: {err}");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            db_status,
            get_sync_data,
            set_sync_config,
            sync_push,
            sync_pull,
            sync_preview,
            apply_startup_prefs,
            apply_color_picker_prefs,
            start_color_pick,
            set_title_bar_color,
            set_provider_secret,
            has_provider_secret,
            delete_provider_secret,
            list_provider_models,
            agent_subscribe,
            agent_start,
            agent_steer,
            agent_approve,
            agent_answer,
            agent_cancel,
            agent_get_plan,
            agent_execute_plan,
            agent_open_workspace,
            agent_get_session,
            agent_list_items,
            agent_update_session,
            agent_get_usage,
            agent_store_generation,
            workspace_list,
            workspace_add,
            workspace_archive,
            workspace_remove,
            workspace_relocate,
            workspace_git_branch,
            open_path
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let RunEvent::ExitRequested { code, api, .. } = event {
                hold_exit_during_sync(app, code, &api);
            }
        });
}

/// 关窗、托盘退出等所有退出路径统一在这里拦截：同步进行中先阻止退出，
/// 等同步闸门释放后再退出，避免 pull 换库中途被掐断
fn hold_exit_during_sync(app: &AppHandle, code: Option<i32>, api: &ExitRequestApi) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let cancel_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        cancel_handle.state::<AppState>().agent.cancel_all().await;
    });
    if !state.sync_guard.is_busy() {
        return;
    }
    api.prevent_exit();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        // 必须先释放闸门再 exit，否则再次触发的 ExitRequested 会继续拦截
        state.sync_guard.wait_idle().await;
        handle.exit(code.unwrap_or(0));
    });
}

/// 日志同时写文件与 stdout：release 下 Windows 没有控制台，只有文件日志能用于排障
fn init_logging(app: &tauri::App) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    let Ok(dir) = app.path().app_log_dir() else {
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt::layer())
            .try_init()
            .ok();
        return;
    };

    if let Err(err) = std::fs::create_dir_all(&dir) {
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt::layer())
            .try_init()
            .ok();
        tracing::warn!("创建日志目录 {} 失败: {err}", dir.display());
        return;
    }

    let file_appender = tracing_appender::rolling::daily(&dir, "app.log");
    let (writer, guard) = tracing_appender::non_blocking(file_appender);
    // guard 必须活到进程结束，否则后台写线程会被立即回收
    std::mem::forget(guard);

    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(writer).with_ansi(false))
        .with(fmt::layer())
        .try_init()
        .ok();
}
