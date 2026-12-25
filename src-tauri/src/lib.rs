mod actions;
mod app_identity;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod apple_intelligence;
mod audio_feedback;
pub mod audio_toolkit;
pub mod cli;
mod clipboard;
mod commands;
mod exit;
mod file_transcription;
mod helpers;
mod input;
mod llm_client;
pub mod logging;
mod managers;
pub mod meeting;
mod overlay;
pub mod portable;
#[cfg(target_os = "linux")]
mod primary_selection;
mod settings;
mod shortcut;
mod signal_handle;
mod spoken_punctuation;
mod transcript_cleanup;
mod transcription_coordinator;
mod tray;
mod tray_i18n;
mod utils;
#[cfg(target_os = "linux")]
pub mod webkit_gc_signal;

pub use cli::CliArgs;
#[cfg(debug_assertions)]
use specta_typescript::{BigIntExportBehavior, Typescript};
use tauri_specta::{collect_commands, collect_events, Builder};

use env_filter::Builder as EnvFilterBuilder;
use managers::audio::AudioRecordingManager;
use managers::history::HistoryManager;
use managers::llm::LlmManager;
use managers::model::ModelManager;
use managers::transcription::TranscriptionManager;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
pub use transcription_coordinator::{
    DictationCancel, TranscriptionActivity, TranscriptionCoordinator,
};

use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Listener, Manager};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};
use tauri_plugin_log::{Builder as LogBuilder, RotationStrategy, Target, TargetKind};

use crate::settings::get_settings;

// Global atomic to store the file log level filter
// We use u8 to store the log::LevelFilter as a number
pub static FILE_LOG_LEVEL: AtomicU8 = AtomicU8::new(log::LevelFilter::Debug as u8);

fn level_filter_from_u8(value: u8) -> log::LevelFilter {
    match value {
        0 => log::LevelFilter::Off,
        1 => log::LevelFilter::Error,
        2 => log::LevelFilter::Warn,
        3 => log::LevelFilter::Info,
        4 => log::LevelFilter::Debug,
        5 => log::LevelFilter::Trace,
        _ => log::LevelFilter::Trace,
    }
}

/// SHUT-02: Flush logs, unregister global shortcuts on the macOS main thread
/// (so CGEventTap is released cleanly while the runloop is still alive),
/// then call `app.exit(code)`. Both clean-quit sites — the tray "quit"
/// menu (`lib.rs` `"quit" =>` arm) and the no-tray `CloseRequested` branch
/// — MUST funnel through this helper.
///
/// Diagnosis (see `.planning/phases/07-macos-clean-shutdown/07-01-PLAN.md`
/// `## Diagnosis`) implicates `tauri-plugin-global-shortcut`'s macOS Drop
/// running from `__cxa_finalize_ranges` on the main thread (Suspect A).
/// Performing the unregister explicitly here, on the main thread, before
/// `app.exit()` avoids the late atexit-driven CGEventTap teardown abort.
///
/// This is intentional fork divergence vs upstream Handy. The
/// `UPSTREAM.md` conflict-rules table flags this helper + its two call
/// sites as "Dictus version wins (SHUT-02)" so future upstream syncs do
/// not silently revert it.
fn flush_and_exit(app: &AppHandle, code: i32) {
    log::info!("SHUT-02: flush_and_exit invoked (code={})", code);
    // Stop the LLM idle watcher thread so it doesn't outlive the process.
    if let Some(llm_manager) = app.try_state::<Arc<LlmManager>>() {
        llm_manager.shutdown();
    }
    log::logger().flush();
    #[cfg(target_os = "macos")]
    {
        use tauri_plugin_global_shortcut::GlobalShortcutExt;
        let app_for_cleanup = app.clone();
        if let Err(e) = app.run_on_main_thread(move || {
            if let Err(err) = app_for_cleanup.global_shortcut().unregister_all() {
                log::warn!("SHUT-02: unregister_all failed during shutdown: {}", err);
            }
        }) {
            log::warn!(
                "SHUT-02: run_on_main_thread for unregister_all failed: {}",
                e
            );
        }
        // `run_on_main_thread` is fire-and-forget. Yield briefly so the
        // closure has a chance to execute on the runloop before `app.exit`
        // posts the quit event and Tauri begins teardown.
        std::thread::sleep(std::time::Duration::from_millis(50));
        log::logger().flush();
    }
    app.exit(code);
}

fn build_console_filter() -> env_filter::Filter {
    let mut builder = EnvFilterBuilder::new();

    match std::env::var("RUST_LOG") {
        Ok(spec) if !spec.trim().is_empty() => {
            if let Err(err) = builder.try_parse(&spec) {
                log::warn!(
                    "Ignoring invalid RUST_LOG value '{}': {}. Falling back to info-level console logging",
                    spec,
                    err
                );
                builder.filter_level(log::LevelFilter::Info);
            }
        }
        _ => {
            builder.filter_level(log::LevelFilter::Info);
        }
    }

    builder.build()
}

fn try_show_main_window(app: &AppHandle) -> bool {
    if let Some(main_window) = app.get_webview_window("main") {
        if let Err(e) = main_window.unminimize() {
            log::error!("Failed to unminimize webview window: {}", e);
        }
        if let Err(e) = main_window.show() {
            log::error!("Failed to show webview window: {}", e);
        }
        if let Err(e) = main_window.set_focus() {
            log::error!("Failed to focus webview window: {}", e);
        }
        #[cfg(target_os = "macos")]
        {
            if let Err(e) = app.set_activation_policy(tauri::ActivationPolicy::Regular) {
                log::error!("Failed to set activation policy to Regular: {}", e);
            }
        }
        return true;
    }

    let webview_labels = app.webview_windows().keys().cloned().collect::<Vec<_>>();
    log::warn!(
        "Main window not found. Webview labels: {:?}",
        webview_labels
    );
    false
}

/// On Wayland, tao 0.34 (Tauri 2.10) puts its header bar inside an `EventBox`
/// whose input window covers the minimize, maximize and close buttons. Once the
/// window has been hidden (it starts hidden and hides to the tray on close), every
/// click lands on that box and the buttons never react (#69, tauri-apps/tauri#11856).
/// Let the buttons take their own clicks. tao 0.36 drops the box; remove this with
/// the Tauri upgrade. On X11 there is no such title bar and this does nothing.
#[cfg(target_os = "linux")]
fn let_title_bar_buttons_take_clicks(window: &tauri::WebviewWindow) {
    use gtk::prelude::*;
    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    if let Some(event_box) = gtk_window
        .titlebar()
        .and_then(|title_bar| title_bar.downcast::<gtk::EventBox>().ok())
    {
        event_box.set_above_child(false);
    }
}

/// No-focus mode for the dev identity, see `app_identity::no_focus_mode`.
fn dev_no_focus(app: &AppHandle) -> bool {
    app_identity::no_focus_mode(
        &app.config().identifier,
        std::env::var(app_identity::DEV_NO_FOCUS_ENV)
            .ok()
            .as_deref(),
    )
}

/// Show the main window for a reason the user did not trigger directly
/// (startup, permission onboarding, single-instance handoff). In dev no-focus
/// mode the window is ordered in behind other windows without activating the
/// app or taking key focus; otherwise this is `show_main_window`.
fn reveal_main_window(app: &AppHandle) {
    if !dev_no_focus(app) {
        show_main_window(app);
        return;
    }
    let Some(window) = app.get_webview_window("main") else {
        log::warn!("Main window not found; not revealing it (dev no-focus mode)");
        return;
    };
    log::info!("Dev no-focus mode: ordering main window in without activating the app");
    #[cfg(target_os = "macos")]
    {
        let _ = app.run_on_main_thread(move || order_back_without_activation(&window));
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Created with `focused(false)`, so showing it does not take focus.
        if let Err(e) = window.show() {
            log::error!("Failed to show webview window: {}", e);
        }
    }
}

/// `orderBack:` makes the window visible behind every other window. Unlike
/// `show()` (`makeKeyAndOrderFront:`) it neither makes it key nor brings it
/// forward, and it never activates the app.
#[cfg(target_os = "macos")]
fn order_back_without_activation(window: &tauri::WebviewWindow) {
    use objc2::{msg_send, runtime::AnyObject};
    match window.ns_window() {
        Ok(ptr) if !ptr.is_null() => unsafe {
            let ns_window = &*(ptr as *mut AnyObject);
            let _: () = msg_send![ns_window, orderBack: std::ptr::null_mut::<AnyObject>()];
        },
        Ok(_) => log::error!("Main window has no NSWindow"),
        Err(e) => log::error!("Failed to get NSWindow: {}", e),
    }
}

fn show_main_window(app: &AppHandle) {
    if try_show_main_window(app) {
        return;
    }

    // Window may not be ready yet during setup; retry after a short delay
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        if !try_show_main_window(&app_clone) {
            log::error!("Main window not found after retry");
        }
    });
}

#[allow(unused_variables)]
fn should_force_show_permissions_window(app: &AppHandle) -> bool {
    #[cfg(target_os = "windows")]
    {
        let model_manager = app.state::<Arc<ModelManager>>();
        let has_downloaded_models = model_manager
            .get_available_models()
            .iter()
            .any(|model| model.is_downloaded);

        if !has_downloaded_models {
            return false;
        }

        let status = commands::audio::get_windows_microphone_permission_status();
        if status.supported && status.overall_access == commands::audio::PermissionAccess::Denied {
            log::info!(
                "Windows microphone permissions are denied; forcing main window visible for onboarding"
            );
            return true;
        }
    }

    false
}

fn initialize_core_logic(app_handle: &AppHandle) {
    // Note: Enigo (keyboard/mouse simulation) is NOT initialized here.
    // The frontend is responsible for calling the `initialize_enigo` command
    // after onboarding completes. This avoids triggering permission dialogs
    // on macOS before the user is ready.

    // Initialize the managers
    let recording_manager = Arc::new(
        AudioRecordingManager::new(app_handle).expect("Failed to initialize recording manager"),
    );
    let model_manager =
        Arc::new(ModelManager::new(app_handle).expect("Failed to initialize model manager"));
    let transcription_manager = Arc::new(
        TranscriptionManager::new(app_handle, model_manager.clone())
            .expect("Failed to initialize transcription manager"),
    );
    let history_manager =
        Arc::new(HistoryManager::new(app_handle).expect("Failed to initialize history manager"));
    let llm_manager =
        Arc::new(LlmManager::new(app_handle).expect("Failed to initialize LLM manager"));

    // Apply accelerator preferences before any model loads
    managers::transcription::apply_accelerator_settings(app_handle);

    // Add managers to Tauri's managed state
    app_handle.manage(recording_manager.clone());
    app_handle.manage(model_manager.clone());
    app_handle.manage(transcription_manager.clone());
    app_handle.manage(history_manager.clone());
    app_handle.manage(llm_manager.clone());

    // Opens the feedback output now, so the first start sound does not wait for it.
    audio_feedback::sync_with_settings(app_handle);

    // Note: Shortcuts are NOT initialized here.
    // The frontend is responsible for calling the `initialize_shortcuts` command
    // after permissions are confirmed (on macOS) or after onboarding completes.
    // This matches the pattern used for Enigo initialization.

    #[cfg(target_os = "linux")]
    webkit_gc_signal::log_gc_signal();
    // Set up signal handlers for toggling transcription
    #[cfg(unix)]
    signal_handle::setup_signal_handler(app_handle.clone());

    // Apply macOS Accessory policy if starting hidden and tray is available.
    // If the tray icon is disabled, keep the dock icon so the user can reopen.
    #[cfg(target_os = "macos")]
    {
        let settings = settings::get_settings(app_handle);
        if settings.start_hidden && settings.show_tray_icon {
            let _ = app_handle.set_activation_policy(tauri::ActivationPolicy::Accessory);
        }
    }
    // Get the current theme to set the appropriate initial icon
    let initial_theme = tray::get_current_theme(app_handle);

    // Choose the appropriate initial icon based on theme
    let initial_icon_path = tray::get_icon_path(initial_theme, tray::TrayIconState::Idle);

    // A missing tray icon file must not panic (#111): fall back to the app
    // icon embedded in the binary, or no icon at all.
    let tray_icon = tray::load_tray_icon(app_handle, initial_icon_path).or_else(|| {
        log::warn!("Using the embedded app icon for the tray instead");
        app_handle
            .default_window_icon()
            .map(|icon| icon.clone().to_owned())
    });
    let mut tray_builder = TrayIconBuilder::new();
    if let Some(icon) = tray_icon {
        tray_builder = tray_builder.icon(icon);
    }

    let tray = tray_builder
        .tooltip(tray::tray_tooltip(app_handle))
        .show_menu_on_left_click(true)
        .icon_as_template(true)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "settings" => {
                show_main_window(app);
            }
            "check_updates" => {
                let settings = settings::get_settings(app);
                if settings.update_checks_enabled
                    && !app_identity::is_dev_identity(&app.config().identifier)
                {
                    show_main_window(app);
                    let _ = app.emit("check-for-updates", ());
                }
            }
            "copy_last_transcript" => {
                tray::copy_last_transcript(app);
            }
            "unload_model" => {
                let transcription_manager = app.state::<Arc<TranscriptionManager>>();
                if !transcription_manager.is_model_loaded() {
                    log::warn!("No model is currently loaded.");
                    return;
                }
                match transcription_manager.unload_model() {
                    Ok(()) => log::info!("Model unloaded via tray."),
                    Err(e) => log::error!("Failed to unload model via tray: {}", e),
                }
            }
            "cancel" => {
                use crate::utils::cancel_current_operation;

                // Use centralized cancellation that handles all operations
                cancel_current_operation(app);
            }
            "quit" => {
                // SHUT-02: graceful shutdown via shared helper. See
                // ## Diagnosis in 07-01-PLAN.md and the doc-comment on
                // flush_and_exit() above for why this funnels through
                // a helper instead of calling app.exit(0) directly.
                flush_and_exit(app, 0);
            }
            id if id.starts_with("model_select:") => {
                let model_id = id.strip_prefix("model_select:").unwrap().to_string();
                let current_model = settings::get_settings(app).selected_model;
                if model_id == current_model {
                    return;
                }
                let app_clone = app.clone();
                std::thread::spawn(move || {
                    match commands::models::switch_active_model(&app_clone, &model_id) {
                        Ok(()) => {
                            log::info!("Model switched to {} via tray.", model_id);
                        }
                        Err(e) => {
                            log::error!("Failed to switch model via tray: {}", e);
                        }
                    }
                    tray::update_tray_menu(&app_clone, &tray::TrayIconState::Idle, None);
                });
            }
            _ => {}
        })
        .build(app_handle)
        .unwrap();
    app_handle.manage(tray);

    // Initialize tray menu with idle state
    utils::update_tray_menu(app_handle, &utils::TrayIconState::Idle, None);

    // Apply show_tray_icon setting
    let settings = settings::get_settings(app_handle);
    if !settings.show_tray_icon {
        tray::set_tray_visibility(app_handle, false);
    }

    // Refresh tray menu when model state changes
    let app_handle_for_listener = app_handle.clone();
    app_handle.listen("model-state-changed", move |_| {
        tray::update_tray_menu(&app_handle_for_listener, &tray::TrayIconState::Idle, None);
    });

    // Get the autostart manager and configure based on user setting
    let autostart_manager = app_handle.autolaunch();
    let settings = settings::get_settings(app_handle);

    if settings.autostart_enabled {
        // Enable autostart if user has opted in
        let _ = autostart_manager.enable();
    } else {
        // Disable autostart if user has opted out
        let _ = autostart_manager.disable();
    }

    // Create the recording overlay window (hidden by default)
    utils::create_recording_overlay(app_handle);
}

#[tauri::command]
#[specta::specta]
fn trigger_update_check(app: AppHandle) -> Result<(), String> {
    let settings = settings::get_settings(&app);
    if !settings.update_checks_enabled || app_identity::is_dev_identity(&app.config().identifier) {
        return Ok(());
    }
    app.emit("check-for-updates", ())
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
#[specta::specta]
fn show_main_window_command(app: AppHandle) -> Result<(), String> {
    reveal_main_window(&app);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run(cli_args: CliArgs) {
    // Detect portable mode before anything else
    portable::init();

    // Parse console logging directives from RUST_LOG, falling back to info-level logging
    // when the variable is unset
    let console_filter = build_console_filter();

    // Generated once: the identity it carries (release `tauri.conf.json`, or
    // merged with `tauri.dev.conf.json` for dev/debug builds) drives every
    // per-identity path, including the single-instance socket below.
    let context = tauri::generate_context!();

    // Clean up stale single-instance socket from a previous crash of this
    // identity. Never touches another identity's socket (e.g. the installed
    // release app while a dev build starts).
    #[cfg(unix)]
    app_identity::remove_stale_single_instance_socket(&context.config().identifier);

    let specta_builder = Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            shortcut::change_binding,
            shortcut::reset_binding,
            shortcut::change_ptt_setting,
            shortcut::change_audio_feedback_setting,
            shortcut::change_audio_feedback_volume_setting,
            shortcut::change_sound_theme_setting,
            shortcut::change_start_hidden_setting,
            shortcut::change_autostart_setting,
            shortcut::change_translate_to_english_setting,
            shortcut::change_selected_language_setting,
            shortcut::change_overlay_position_setting,
            shortcut::change_debug_mode_setting,
            shortcut::change_word_correction_threshold_setting,
            shortcut::change_extra_recording_buffer_setting,
            shortcut::change_paste_delay_ms_setting,
            shortcut::change_paste_method_setting,
            shortcut::get_available_typing_tools,
            shortcut::change_typing_tool_setting,
            shortcut::change_external_script_path_setting,
            shortcut::change_clipboard_handling_setting,
            shortcut::change_auto_submit_setting,
            shortcut::change_auto_submit_key_setting,
            shortcut::change_enable_cloud_providers_setting,
            shortcut::change_post_process_base_url_setting,
            shortcut::change_post_process_api_key_setting,
            shortcut::change_post_process_model_setting,
            shortcut::set_post_process_provider,
            shortcut::fetch_post_process_models,
            shortcut::add_post_process_prompt,
            shortcut::update_post_process_prompt,
            shortcut::delete_post_process_prompt,
            shortcut::set_post_process_selected_prompt,
            shortcut::add_smart_mode,
            shortcut::update_smart_mode,
            shortcut::delete_smart_mode,
            shortcut::set_active_smart_mode,
            shortcut::list_smart_modes,
            shortcut::set_smart_mode_binding,
            shortcut::clear_smart_mode_binding,
            shortcut::smart_mode_templates,
            shortcut::update_custom_words,
            shortcut::suspend_binding,
            shortcut::resume_binding,
            shortcut::suspend_all_shortcuts,
            shortcut::resume_all_shortcuts,
            shortcut::change_mute_while_recording_setting,
            shortcut::change_append_trailing_space_setting,
            shortcut::change_log_transcripts_setting,
            shortcut::change_lazy_stream_close_setting,
            shortcut::change_app_language_setting,
            shortcut::change_update_checks_setting,
            shortcut::change_keyboard_implementation_setting,
            shortcut::get_keyboard_implementation,
            shortcut::change_show_tray_icon_setting,
            shortcut::change_whisper_accelerator_setting,
            shortcut::change_ort_accelerator_setting,
            shortcut::change_whisper_gpu_device,
            shortcut::get_available_accelerators,
            shortcut::handy_keys::start_handy_keys_recording,
            shortcut::handy_keys::stop_handy_keys_recording,
            trigger_update_check,
            show_main_window_command,
            commands::cancel_operation,
            commands::is_portable,
            commands::get_app_dir_path,
            commands::get_app_settings,
            commands::get_default_settings,
            commands::get_log_dir_path,
            commands::set_log_level,
            commands::open_recordings_folder,
            commands::open_log_dir,
            commands::open_app_data_dir,
            commands::check_apple_intelligence_available,
            commands::initialize_enigo,
            commands::initialize_shortcuts,
            commands::simulate_updater_restart,
            commands::prepare_for_exit,
            commands::exit_aborted,
            commands::models::get_available_models,
            commands::models::get_model_info,
            commands::models::download_model,
            commands::models::delete_model,
            commands::models::cancel_download,
            commands::models::set_active_model,
            commands::models::get_current_model,
            commands::models::get_transcription_model_status,
            commands::models::is_model_loading,
            commands::models::has_any_models_available,
            commands::models::has_any_models_or_downloads,
            commands::llm::get_llm_models,
            commands::llm::download_llm_model,
            commands::llm::cancel_llm_download,
            commands::llm::delete_llm_model,
            commands::llm::set_active_llm_model,
            commands::llm::get_active_llm_model,
            commands::llm::import_custom_llm_model,
            commands::audio::update_microphone_mode,
            commands::audio::get_microphone_mode,
            commands::audio::get_windows_microphone_permission_status,
            commands::audio::open_microphone_privacy_settings,
            commands::audio::get_available_microphones,
            commands::audio::set_selected_microphone,
            commands::audio::get_selected_microphone,
            commands::audio::get_available_output_devices,
            commands::audio::set_selected_output_device,
            commands::audio::get_selected_output_device,
            commands::audio::preview_sound_pack,
            commands::audio::check_custom_sounds,
            commands::audio::set_clamshell_microphone,
            commands::audio::get_clamshell_microphone,
            commands::audio::is_recording,
            commands::transcription::set_model_unload_timeout,
            commands::transcription::get_model_load_status,
            commands::transcription::unload_model_manually,
            commands::history::get_history_entries,
            commands::history::toggle_history_entry_saved,
            commands::history::get_audio_file_path,
            commands::history::delete_history_entry,
            commands::history::retry_history_entry_transcription,
            commands::history::update_history_limit,
            commands::history::update_recording_retention_period,
            commands::file_transcription::supported_audio_extensions,
            commands::file_transcription::inspect_audio_file,
            commands::file_transcription::transcribe_audio_file,
            commands::file_transcription::cancel_file_transcription,
            helpers::clamshell::is_laptop,
            meeting::commands::start_meeting_recording,
            meeting::commands::stop_meeting_recording,
            meeting::commands::meeting_recording_status,
        ])
        .events(collect_events![
            managers::history::HistoryUpdatePayload,
            managers::llm::LlmDownloadProgress,
            file_transcription::FileTranscriptionProgress,
        ]);

    #[cfg(debug_assertions)] // <- Only export on non-release builds
    specta_builder
        .export(
            Typescript::default().bigint(BigIntExportBehavior::Number),
            "../src/bindings.ts",
        )
        .expect("Failed to export typescript bindings");

    let invoke_handler = specta_builder.invoke_handler();

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            logging::TEXT_ECHOING_TARGETS
                .iter()
                .fold(LogBuilder::new(), |log, &(target, level)| {
                    log.level_for(target, level)
                })
                .level(log::LevelFilter::Trace) // Set to most verbose level globally
                .max_file_size(500_000)
                .rotation_strategy(RotationStrategy::KeepOne)
                .clear_targets()
                .targets([
                    // Console output respects RUST_LOG environment variable
                    Target::new(TargetKind::Stdout).filter({
                        let console_filter = console_filter.clone();
                        move |metadata| console_filter.enabled(metadata)
                    }),
                    // File logs respect the user's settings (stored in FILE_LOG_LEVEL atomic)
                    Target::new(if let Some(data_dir) = portable::data_dir() {
                        TargetKind::Folder {
                            path: data_dir.join("logs"),
                            file_name: Some("dictus".into()),
                        }
                    } else {
                        TargetKind::LogDir {
                            file_name: Some("dictus".into()),
                        }
                    })
                    .filter(|metadata| {
                        let file_level = FILE_LOG_LEVEL.load(Ordering::Relaxed);
                        metadata.level() <= level_filter_from_u8(file_level)
                    }),
                ])
                .build(),
        );

    #[cfg(target_os = "macos")]
    {
        builder = builder.plugin(tauri_nspanel::init());
    }

    builder
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            let received = transcription_coordinator::received(app);
            if args.iter().any(|a| a == "--toggle-transcription") {
                signal_handle::send_transcription_input(app, received, "transcribe", "CLI");
            } else if args.iter().any(|a| a == "--toggle-post-process") {
                signal_handle::send_transcription_input(
                    app,
                    received,
                    "transcribe_with_post_process",
                    "CLI",
                );
            } else if args.iter().any(|a| a == "--cancel") {
                crate::utils::cancel_current_operation(app);
            } else {
                // A relaunch (script, `tauri dev` restart, Finder) is not an
                // explicit "raise the window": no focus grab in dev no-focus mode.
                reveal_main_window(app);
            }
        }))
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_macos_permissions::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![]),
        ))
        .manage(cli_args.clone())
        .manage(meeting::MeetingRecorder::default())
        .setup(move |app| {
            specta_builder.mount_events(app);

            // Create main window programmatically so we can set data_directory
            // for portable mode (redirects WebView2 cache to portable Data dir)
            let mut win_builder =
                tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("/".into()))
                    .title(&app.package_info().name)
                    .inner_size(680.0, 570.0)
                    .min_inner_size(680.0, 570.0)
                    .resizable(true)
                    .maximizable(false)
                    .visible(false)
                    .focused(!dev_no_focus(app.handle()));

            if let Some(data_dir) = portable::data_dir() {
                win_builder = win_builder.data_directory(data_dir.join("webview"));
            }

            #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
            let main_window = win_builder.build()?;
            #[cfg(target_os = "linux")]
            let_title_bar_buttons_take_clicks(&main_window);

            let mut settings = get_settings(app.handle());

            // CLI --debug flag overrides debug_mode and log level (runtime-only, not persisted)
            if cli_args.debug {
                settings.debug_mode = true;
                settings.log_level = settings::LogLevel::Trace;
            }

            let tauri_log_level: tauri_plugin_log::LogLevel = settings.log_level.into();
            let file_log_level: log::Level = tauri_log_level.into();
            // Store the file log level in the atomic for the filter to use
            FILE_LOG_LEVEL.store(file_log_level.to_level_filter() as u8, Ordering::Relaxed);
            logging::set_log_transcripts(settings.log_transcripts);
            let app_handle = app.handle().clone();
            let dictation_cancel = DictationCancel::new();
            app.manage(TranscriptionCoordinator::new(
                app_handle.clone(),
                dictation_cancel.clone(),
            ));
            // Shared-engine arbiter and the imported-file job slot. Registered
            // before initialize_core_logic so both the dictation pipeline and
            // the import commands can reach them.
            app.manage(Arc::new(TranscriptionActivity::new()));
            app.manage(dictation_cancel);
            app.manage(Arc::new(file_transcription::FileTranscriptionState::new()));

            initialize_core_logic(&app_handle);

            // Pre-warm GPU/accelerator enumeration on a background thread.
            // The first call into transcribe_rs::whisper_cpp::gpu::list_gpu_devices
            // loads the Metal/Vulkan backend and probes devices, which can take
            // several seconds. Without this, that cost is paid synchronously the
            // first time the user opens the Advanced settings page (which calls
            // the get_available_accelerators command), causing a UI freeze.
            // Result is cached in a OnceLock inside the transcription manager.
            std::thread::spawn(|| {
                let _ = crate::managers::transcription::get_available_accelerators();
            });

            // Hide tray icon if --no-tray was passed
            if cli_args.no_tray {
                tray::set_tray_visibility(&app_handle, false);
            }

            // Show main window only if not starting hidden.
            // CLI --start-hidden flag overrides the setting.
            // But if permission onboarding is required, always show the window.
            let should_hide = settings.start_hidden || cli_args.start_hidden;
            let should_force_show = should_force_show_permissions_window(&app_handle);

            // If start_hidden but tray is disabled, we must show the window
            // anyway. Without a tray icon, the dock is the only way back in.
            let tray_available = settings.show_tray_icon && !cli_args.no_tray;
            if should_force_show || !should_hide || !tray_available {
                reveal_main_window(&app_handle);
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let settings = get_settings(window.app_handle());
                let tray_visible =
                    settings.show_tray_icon && !window.app_handle().state::<CliArgs>().no_tray;

                if tray_visible {
                    // Tray is available: hide the window, app lives in the tray
                    api.prevent_close();
                    let _res = window.hide();

                    #[cfg(target_os = "macos")]
                    {
                        let res = window
                            .app_handle()
                            .set_activation_policy(tauri::ActivationPolicy::Accessory);
                        if let Err(e) = res {
                            log::error!("Failed to set activation policy: {}", e);
                        }
                    }
                } else {
                    // No tray: actually quit so the user doesn't get a zombie process.
                    // SHUT-02: route through flush_and_exit so the no-tray path gets
                    // the same log-flush + main-thread global-shortcut unregister as
                    // the tray "quit" menu (Pitfall 3 in 07-RESEARCH.md — symmetric fix).
                    let app_handle = window.app_handle().clone();
                    flush_and_exit(&app_handle, 0);
                }
            }
            tauri::WindowEvent::ThemeChanged(theme) => {
                log::info!("Theme changed to: {:?}", theme);
                // Update tray icon to match new theme, maintaining idle state
                utils::change_tray_icon(window.app_handle(), utils::TrayIconState::Idle);
            }
            _ => {}
        })
        .invoke_handler(invoke_handler)
        .build(context)
        .expect("error while building tauri application")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = &event {
                show_main_window(app);
            }
            // Every quit path ends here (a Windows update is the exception, see
            // `commands::prepare_for_exit`): finalize a meeting recording's open
            // files, unmute, finish saving to History.
            if let tauri::RunEvent::Exit = &event {
                if let Some(recorder) = app.try_state::<meeting::MeetingRecorder>() {
                    recorder.stop();
                }
                exit::prepare(app);
            }
            let _ = (app, event); // suppress unused warnings on non-macOS
        });
}
