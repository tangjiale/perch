mod agent_hub;
mod agent_presets;
mod app_credentials;
mod app_excel;
mod assignment_inbox;
mod assignment_notifications;
mod backup;
mod backup_cron;
mod bookmark_apps;
mod browser_bookmarks;
mod bug_steps;
mod credential_vault;
mod data;
mod dingtalk_calendar;
mod environment;
mod exchange_rates;
mod http_client;
mod image_actions;
mod integrations;
mod knowledge;
mod local_bugs;
mod local_skills;
mod mac_notch;
mod mail;
mod mail_history;
mod mcp;
mod mcp_server;
mod mobile_download;
mod meetings;
mod mobile;
mod meeting_realtime;
mod meeting_speech;
mod natapp;
mod open_source_tools;
mod parser;
mod password_vault;
mod password_vault_excel;
mod prompt_optimizer;
mod provider_models;
mod requirement_files;
mod requirements;
mod s3_backup;
mod shared_tables;
pub mod storage;
mod streaming;
mod task_reminders;
mod tray;
mod video_downloader;
mod updater;
mod website_icon;
mod zentao;
mod zentao_auth;
use serde_json::Value;
use std::sync::Mutex;
use tauri::{Manager, State};
pub struct AppState {
    pub store: Mutex<storage::Store>,
}
#[tauri::command]
fn workspace_snapshot(state: State<AppState>) -> Result<Value, String> {
    state.store.lock().map_err(|e| e.to_string())?.workspace_snapshot()
}
#[tauri::command]
fn task_page(state: State<AppState>, query: Value) -> Result<Value, String> {
    state
        .store
        .lock()
        .map_err(|e| e.to_string())?
        .task_page(query)
}
#[tauri::command]
fn storage_info(state: State<AppState>) -> Result<Value, String> {
    Ok(state.store.lock().map_err(|e| e.to_string())?.info())
}
macro_rules! commands {
 ($($save:ident,$delete:ident,$kind:literal);*$(;)?)=>{$(
 #[tauri::command] fn $save(state:State<AppState>,value:Value)->Result<Value,String>{state.store.lock().map_err(|e|e.to_string())?.save($kind,value)}
 #[tauri::command] fn $delete(state:State<AppState>,id:String,revision:Option<i64>)->Result<(),String>{state.store.lock().map_err(|e|e.to_string())?.delete($kind,&id,revision)}
 )*};
}
commands!(save_project,delete_project,"project";save_app,delete_app,"app";save_category,delete_category,"category";save_model,delete_model,"model";save_agent,delete_agent,"agent";save_knowledge,delete_knowledge,"knowledge";save_document,delete_document,"document";save_conversation,delete_conversation,"conversation";save_message,delete_message,"message");
#[tauri::command]
fn save_provider(
    state: State<AppState>,
    value: Value,
    secret: Option<String>,
) -> Result<Value, String> {
    state
        .store
        .lock()
        .map_err(|e| e.to_string())?
        .save_provider_with_secret(value, secret.as_deref())
}
#[tauri::command]
fn delete_provider(
    state: State<AppState>,
    id: String,
    revision: Option<i64>,
) -> Result<(), String> {
    state
        .store
        .lock()
        .map_err(|e| e.to_string())?
        .delete("provider", &id, revision)
}
#[tauri::command]
fn save_connection(state: State<AppState>, value: Value) -> Result<Value, String> {
    zentao_auth::save_existing(state, value)
}
#[tauri::command]
fn delete_connection(
    state: State<AppState>,
    id: String,
    revision: Option<i64>,
) -> Result<(), String> {
    zentao_auth::delete_connection(state, id, revision)
}
#[tauri::command]
async fn save_task(state: State<'_, AppState>, value: Value) -> Result<Value, String> {
    zentao::save_task(state, value).await
}
#[tauri::command]
async fn delete_task(
    state: State<'_, AppState>,
    id: String,
    revision: Option<i64>,
) -> Result<(), String> {
    zentao::delete_task(&state, &id, revision).await
}
#[tauri::command]
async fn data_backup(app: tauri::AppHandle, destination: String) -> Result<(), String> {
    let backup_guard = backup::maintenance_guard()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _backup_guard = backup_guard;
        let source = app
            .state::<AppState>()
            .store
            .lock()
            .map_err(|_| "工作空间不可用")?
            .backup_source();
        source.write(std::path::Path::new(&destination), |_| {})
    })
    .await
    .map_err(|_| "完整备份导出异常中断，请重试")?
}
pub(crate) fn ensure_background_idle() -> Result<(), String> {
    integrations::ensure_idle()?;
    prompt_optimizer::ensure_idle()?;
    zentao::ensure_idle()?;
    dingtalk_calendar::ensure_idle()?;
    mail::ensure_idle()?;
    meeting_realtime::ensure_all_idle()?;
    mcp_server::ensure_idle()?;
    mobile::ensure_idle()?;
    Ok(())
}
#[tauri::command]
async fn storage_move(app: tauri::AppHandle, target: String) -> Result<Value, String> {
    let backup_guard = backup::maintenance_guard()?;
    let info = tauri::async_runtime::spawn_blocking(move || {
        let _backup_guard = backup_guard;
        let manager = app.state::<natapp::NatappManager>();
        let _tools_guard = manager.maintenance_guard()?;
        ensure_background_idle()?;
        let state = app.state::<AppState>();
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        ensure_background_idle()?;
        let next = store.migrate_copy(std::path::Path::new(&target))?;
        let _ = natapp::close_console(&app);
        app_credentials::close_embedded_apps(&app);
        app.state::<mcp_server::McpServerManager>().stop();
        next.activate_default_bootstrap()?;
        app.state::<mobile::Mobile>().stop();
        *store = next;
        Ok::<Value, String>(store.info())
    })
    .await
    .map_err(|_| "存储目录迁移任务异常中断，请重试")??;
    Ok(info)
}
#[tauri::command]
async fn data_restore(
    app: tauri::AppHandle,
    archive: String,
    target: String,
) -> Result<Value, String> {
    let backup_guard = backup::maintenance_guard()?;
    let info = tauri::async_runtime::spawn_blocking(move || {
        let _backup_guard = backup_guard;
        let manager = app.state::<natapp::NatappManager>();
        let _tools_guard = manager.maintenance_guard()?;
        ensure_background_idle()?;
        let state = app.state::<AppState>();
        let mut store = state.store.lock().map_err(|e| e.to_string())?;
        ensure_background_idle()?;
        let next = storage::Store::restore_to(
            std::path::Path::new(&archive),
            std::path::Path::new(&target),
        )?;
        let _ = natapp::close_console(&app);
        app_credentials::close_embedded_apps(&app);
        app.state::<mcp_server::McpServerManager>().stop();
        next.activate_default_bootstrap()?;
        app.state::<mobile::Mobile>().stop();
        *store = next;
        Ok::<Value, String>(store.info())
    })
    .await
    .map_err(|_| "备份恢复任务异常中断，请重试")??;
    Ok(info)
}
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol(
            "perch-audio",
            meetings::audio_stream::handle_protocol,
        )
        .manage(mobile::Mobile::default())
        .manage(meeting_realtime::replay::Replays::default())
        .manage(natapp::NatappManager::default())
        .manage(app_credentials::EmbeddedManager::default())
        .manage(mcp_server::McpServerManager::default())
        .manage(agent_hub::AgentHubManager::default())
        .manage(video_downloader::VideoDownloaderManager::default())
        .manage(http_client::HttpClientManager::default())
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("desktop-interaction")
                // 在文档加载前覆盖所有 frame，不放宽邮件 iframe 的沙箱限制。
                .js_init_script_on_all_frames(include_str!("desktop-interaction.js"))
                .on_navigation(|webview, url| {
                    if webview.label() != "main" {
                        return true;
                    }
                    matches!(url.scheme(), "tauri" | "asset" | "about" | "blob" | "data")
                        || matches!(
                            url.host_str(),
                            Some("tauri.localhost" | "asset.localhost" | "127.0.0.1" | "localhost")
                        )
                })
                .build(),
        )
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            tray::show_main(app)
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let store = storage::Store::open_default().map_err(std::io::Error::other)?;
            if let Err(error) = app
                .state::<natapp::NatappManager>()
                .cleanup_stale_configs(&store.root.join("tools/natapp"))
            {
                eprintln!("NATAPP 临时配置清理失败：{error}");
            }
            app.manage(AppState {
                store: Mutex::new(store),
            });
            mac_notch::init(app.handle());
            tray::init(app).map_err(std::io::Error::other)?;
            mail::start_background(app.handle().clone());
            zentao::background::start(app.handle().clone());
            dingtalk_calendar::start(app.handle().clone());
            task_reminders::start(app.handle().clone());
            assignment_notifications::start(app.handle().clone());
            backup::start(app.handle().clone());
            mobile::resume(app.handle().clone());
            mcp_server::start_if_enabled(app.handle().clone());
            agent_hub::start_usage_scheduler(app.handle().clone());
            Ok(())
        })
        .on_window_event(tray::on_window_event)
        .invoke_handler({
            let handler: fn(tauri::ipc::Invoke<tauri::Wry>) -> bool = tauri::generate_handler![
            environment::environment_list,
            environment::environment_reveal,
            environment::environment_change,
            environment::environment_apply,
            assignment_notifications::assignment_notification_list,
            assignment_notifications::assignment_notification_read,
            assignment_notifications::assignment_notification_read_entity,
            exchange_rates::get_exchange_rates,
            video_downloader::video_downloader_env,
            video_downloader::video_downloader_install_engine,
            video_downloader::video_downloader_parse,
            video_downloader::video_downloader_start,
            video_downloader::video_downloader_cancel,
            video_downloader::video_downloader_open_path,
            video_downloader::video_downloader_preview_frame,
            mac_notch::meeting_notch_sync,
            mac_notch::recording_hud_state,
            mac_notch::recording_hud_action,
            mac_notch::recording_hud_set_expanded,
            mac_notch::recording_hud_drag,
            http_client::http_client_load,
            http_client::http_client_send,
            http_client::http_client_cancel,
            http_client::http_client_save_collection,
            http_client::http_client_delete_collection,
            http_client::http_client_save_request,
            http_client::http_client_delete_request,
            http_client::http_client_save_environment,
            http_client::http_client_delete_environment,
            http_client::http_client_toggle_history_star,
            http_client::http_client_delete_history,
            http_client::http_client_clear_history,
            http_client::http_client_import_collections,
            http_client::http_client_save_response_file,
            mobile::mobile_control,
            workspace_snapshot,
            task_page,
            mobile_download::latest_mobile_release,
            mobile_download::download_mobile_package,
            backup::backup_state,
            backup::backup_save,
            backup::backup_test,
            backup::backup_refresh,
            backup::backup_create,
            backup::backup_verify,
            backup::backup_retry,
            backup::backup_restore,
            backup::backup_download,
            task_reminders::task_reminder_permission,
            tray::tray_preferences,
            tray::tray_preferences_save,
            mail::mail_accounts,
            mail::mail_account_save,
            mail::mail_account_delete,
            mail::mail_account_test,
            mail::mail_sync,
            mail::mail_folders,
            mail::mail_messages,
            mail::mail_message,
            mail::mail_message_flag,
            mail::mail_message_move,
            mail::mail_attachment_save,
            mail::mail_drafts,
            mail::mail_draft_save,
            mail::mail_draft_delete,
            mail::mail_send,
            mail::mail_unread,
            mail::mail_unread_count,
            mail_history::mail_delivery_history,
            updater::updater_status,
            updater::update_prepare,
            zentao_auth::zentao_connect,
            zentao_auth::zentao_auth_preferences,
            zentao_auth::zentao_reveal_password,
            website_icon::website_icon_fetch,
            browser_bookmarks::read_browser_bookmarks,
            bookmark_apps::import_browser_bookmark_apps,
            app_excel::preview_app_excel,
            app_excel::save_app_excel_template,
            bookmark_apps::pick_app_excel,
            bookmark_apps::import_app_excel,
            app_credentials::get_app_credentials,
            app_credentials::save_app_details,
            app_credentials::open_embedded_app,
            app_credentials::embedded_tabs_state,
            app_credentials::embedded_tab_action,
            mcp::mcp_list,
            mcp::mcp_save,
            mcp::mcp_delete,
            mcp_server::mcp_server_status,
            mcp_server::mcp_server_save_config,
            mcp_server::mcp_server_start,
            mcp_server::mcp_server_stop,
            mcp_server::mcp_server_reveal_token,
            mcp_server::mcp_server_regenerate_token,
            mcp_server::mcp_server_copy_snippet,
            mcp_server::mcp_server_quick_install,
            mcp_server::mcp_server_quick_uninstall,
            dingtalk_calendar::dingtalk_calendar_state,
            dingtalk_calendar::dingtalk_calendar_save,
            dingtalk_calendar::dingtalk_calendar_sync,
            storage_info,
            natapp::portal::natapp_open_console,
            natapp::portal::natapp_account_configured,
            natapp::portal::natapp_disconnect_account,
            natapp::portal::natapp_sync_tunnels,
            natapp::portal::natapp_create_free_tunnel,
            natapp::portal::natapp_read_target,
            natapp::portal::natapp_configure_target,
            natapp::natapp_state,
            natapp::natapp_client_release,
            natapp::natapp_reveal_token,
            natapp::natapp_copy_token,
            natapp::natapp_install,
            natapp::natapp_save,
            natapp::natapp_delete,
            natapp::natapp_start,
            natapp::natapp_stop,
            natapp::natapp_open_inspection,
            natapp::natapp_logs,
            requirements::list_requirements,
            requirements::get_requirement,
            requirements::save_requirement,
            requirements::delete_requirement,
            save_task,
            delete_task,
            save_project,
            delete_project,
            save_app,
            delete_app,
            save_category,
            delete_category,
            save_provider,
            delete_provider,
            save_model,
            delete_model,
            save_agent,
            delete_agent,
            local_skills::local_skills_import,
            local_skills::local_skills_set_enabled,
            local_skills::save_skill,
            local_skills::delete_skill,
            save_knowledge,
            delete_knowledge,
            save_document,
            delete_document,
            save_conversation,
            delete_conversation,
            save_message,
            delete_message,
            save_connection,
            delete_connection,
            data_backup,
            storage_move,
            data_restore,
            integrations::provider_test,
            provider_models::provider_models,
            provider_models::provider_models_import,
            integrations::chat_send,
            integrations::chat_set_model,
            integrations::chat_cancel,
            prompt_optimizer::prompt_list,
            prompt_optimizer::prompt_save,
            prompt_optimizer::prompt_delete,
            prompt_optimizer::prompt_generate,
            prompt_optimizer::prompt_cancel,
            meeting_realtime::meeting_realtime_start,
            meeting_realtime::meeting_realtime_push,
            meeting_realtime::meeting_realtime_stop,
            meeting_speech::meeting_speech_status,
            meeting_speech::meeting_speech_recommendation,
            meeting_speech::install_meeting_speech_model,
            meeting_speech::uninstall_meeting_speech_model,
            meeting_speech::meeting_speech_preferences,
            meeting_speech::save_meeting_speech_preferences,
            meeting_speech::prepare_meeting_speech_model,
            meeting_speech::meeting_speaker_model_status,
            meeting_speech::install_meeting_speaker_model,
            meetings::meeting_list,
            meetings::meeting_get,
            meetings::groups::meeting_groups,
            meetings::meeting_save,
            meetings::meeting_delete,
            meetings::meeting_append_audio,
            meetings::meeting_transcribe,
            meeting_realtime::replay::meeting_local_preview,
            meeting_realtime::replay::meeting_local_finish,
            meetings::speakers::meeting_diarize,
            meetings::speaker_profiles::meeting_mark_speaker,
            meetings::speaker_profiles::meeting_speaker_profiles,
            meetings::speaker_profiles::meeting_speaker_profile_rename,
            meetings::speaker_profiles::meeting_speaker_profile_delete,
            meetings::meeting_generate,
            meetings::meeting_audio,
            meetings::audio_stream::meeting_audio_stream,
            meetings::audio_stream::meeting_audio_export,
            meetings::meeting_action_complete,
            meetings::meeting_action_task,
            meetings::meeting_add_marker,
            zentao::zentao_sync,
            zentao::assignment::zentao_task_assignment,
            zentao::bug_history::zentao_bug_history,
            zentao::media::zentao_task_image_read,
            zentao::media::zentao_bug_image_read,
            zentao::media::zentao_bug_history_image_read,
            image_actions::image_clipboard_write,
            image_actions::image_download,
            requirement_files::download_requirement_attachment,
            zentao::media::zentao_task_image_upload,
            local_bugs::local_bug_save,
            local_bugs::local_bug_delete,
            shared_tables::list_shared_tables,
            shared_tables::save_shared_table,
            shared_tables::delete_shared_table,
            shared_tables::list_shared_table_groups,
            shared_tables::save_shared_table_group,
            shared_tables::delete_shared_table_group,
            open_source_tools::list_open_source_tools,
            open_source_tools::save_open_source_tool,
            open_source_tools::delete_open_source_tool,
            open_source_tools::list_open_source_tool_categories,
            open_source_tools::save_open_source_tool_category,
            open_source_tools::delete_open_source_tool_category,
            open_source_tools::export_open_source_tools,
            password_vault::list_password_vault,
            password_vault::save_password_vault,
            password_vault::delete_password_vault,
            password_vault::reveal_password_vault,
            password_vault::copy_password_vault,
            password_vault::match_password_vault_by_url,
            password_vault::read_password_vault_credentials,
            password_vault::import_password_vault_excel,
            password_vault_excel::preview_password_vault_excel,
            password_vault_excel::save_password_vault_template,
            assignment_notifications::send_system_notification,
            zentao::bug_create::zentao_bug_create_options,
            zentao::bug_create::zentao_bug_create,
            zentao::bugs::zentao_bugs_sync,
            zentao::bugs::zentao_bug_save,
            zentao::users::zentao_bug_assignees,
            zentao::bugs::zentao_bug_transition,
            zentao::bugs::zentao_bug_delete,
            knowledge::knowledge_import,
            knowledge::knowledge_retry,
            knowledge::knowledge_export,
            knowledge::knowledge_index,
            agent_hub::agent_hub_projects_list,
            agent_hub::agent_hub_project_upsert,
            agent_hub::agent_hub_project_pin,
            agent_hub::agent_hub_project_archive,
            agent_hub::agent_hub_project_delete,
            agent_hub::agent_hub_conversations_list,
            agent_hub::agent_hub_conversation_create,
            agent_hub::agent_hub_conversation_collab_save,
            agent_hub::agent_hub_conversation_selection_save,
            agent_hub::agent_hub_conversation_get,
            agent_hub::agent_hub_git_file_diff,
            agent_hub::agent_hub_conversation_token_stats,
            agent_hub::agent_hub_conversation_pin_constraint,
            agent_hub::agent_hub_conversation_unpin_constraint,
            agent_hub::agent_hub_conversation_archive,
            agent_hub::agent_hub_conversation_rename,
            agent_hub::agent_hub_conversation_pin,
            agent_hub::agent_hub_conversation_move,
            agent_hub::agent_hub_conversation_delete,
            agent_hub::agent_hub_approve_plan,
            agent_hub::agent_hub_connections_list,
            agent_hub::agent_hub_connection_save,
            agent_hub::agent_hub_probe,
            agent_hub::agent_hub_models_list,
            agent_hub::agent_hub_usage_list,
            agent_hub::agent_hub_usage_refresh,
            agent_hub::agent_hub_usage_preferences,
            agent_hub::agent_hub_usage_preferences_save,
            agent_hub::agent_hub_active_count,
            agent_hub::agent_hub_cancel,
            agent_hub::agent_hub_permission_respond,
            agent_hub::agent_hub_save_attachment,
            agent_hub::attachments::agent_hub_open_attachment,
            agent_hub::agent_hub_read_local_image,
            agent_hub::agent_hub_compact,
            agent_hub::agent_hub_send,
            agent_hub::agent_hub_create_from_work_item
            ];
            move |invoke: tauri::ipc::Invoke<tauri::Wry>| {
                let webview = invoke.message.webview_ref();
                let label = webview.label();
                let window = webview.window();
                let window_label = window.label();
                let command = invoke.message.command();
                let registered = if window_label.starts_with("embedded-app-") {
                    app_credentials::is_embedded_shell(window.app_handle(), window_label)
                } else { false };
                if !app_credentials::allow_embedded_invoke(window_label, label, command, registered) {
                    invoke.resolver.reject("此窗口无权执行该操作。");
                    return true;
                }
                handler(invoke)
            }
        })
        .build(tauri::generate_context!())
        .expect("无法启动栖点")
        .run(|app, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                meeting_realtime::shutdown_all();
                app.state::<natapp::NatappManager>().shutdown();
                app.state::<mcp_server::McpServerManager>().shutdown();
                app.state::<agent_hub::AgentHubManager>().shutdown_all();
                app.state::<video_downloader::VideoDownloaderManager>().shutdown();
                app.state::<http_client::HttpClientManager>().shutdown();
                mac_notch::shutdown(app);
            }
            tray::on_run_event(app, event);
        });
}
