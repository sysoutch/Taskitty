//! The Settings overlay.

use super::*;

/// Settings overlay opened from the gear button in the rail footer. Currently
/// hosts controls for the local automation API server (status, start/stop and
/// token copy) plus multi-line usage info; future app settings will land here
/// too. It is mounted only while open, so its load tasks run with fresh state
/// on every open.
pub(super) fn SettingsOverlay(m: AppModel) -> impl IntoView {
    let active_tab = RwSignal::new("general");
    // The outer navigation selects a broad area. The secondary tabs keep each
    // area scannable without splitting any saved preference into a new screen.
    let active_subtab = RwSignal::new("theme");
    let voice_backend = RwSignal::new(load_voice_backend());
    let spoken_confirmations = RwSignal::new(load_spoken_voice_confirmations());
    let native_voice = RwSignal::new(crate::ipc::NativeVoiceStatus::default());
    let native_voice_error = RwSignal::new(String::new());
    let native_installing = RwSignal::new(false);
    let llm_provider = RwSignal::new("rules".to_string());
    let llm_base_url = RwSignal::new("http://127.0.0.1:11434".to_string());
    let llm_model = RwSignal::new("qwen3:8b".to_string());
    let llm_api_key = RwSignal::new(String::new());
    let llm_has_api_key = RwSignal::new(false);
    let llm_models = RwSignal::new(Vec::<String>::new());
    let llm_busy = RwSignal::new(false);
    let llm_message = RwSignal::new(String::new());
    let llm_error = RwSignal::new(String::new());
    let comfyui_url = RwSignal::new(load_comfyui_url());
    let scan_prefix = RwSignal::new("192.168.1".to_string());
    let scan_results = RwSignal::new(Vec::<String>::new());
    let scan_busy = RwSignal::new(false);
    let status = RwSignal::new(crate::ipc::ApiStatus {
        running: false,
        url: String::new(),
        pid: None,
    });
    // Last failure of a server operation (status check / start / stop); empty when healthy.
    // Rendered as the red "Error" state on the Local server card — errors used to only
    // flash in the global status bar and left the pill misleadingly green-tinted.
    let server_error = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let token = RwSignal::new(String::new());
    let token_visible = RwSignal::new(false);
    // Android companion (opt-in LAN pairing + offline sync). Every command returns a full
    // status snapshot, so one signal drives the whole card. Paired-device tokens are
    // deliberately never surfaced here — they appear once on the phone's pairing page.
    let companion = RwSignal::new(crate::ipc::CompanionStatus {
        enabled: false,
        mode: "lan".into(),
        bind_address: String::new(),
        port: 0,
        url: String::new(),
        tls_fingerprint: None,
        pairing_code: None,
        qr_svg: None,
        devices: Vec::new(),
    });
    let companion_busy = RwSignal::new(false);
    let worker_config = RwSignal::new(crate::ipc::WorkerConfig {
        project_dir: String::new(), workspace: String::new(), provider: "openai-compatible".into(),
        model: "qwen3.8-flash-next-coder-iq1_m".into(), schedule_enabled: false,
        interval_minutes: 60, auto_approve: false, last_scheduled_at: 0,
    });
    let worker_status = RwSignal::new(crate::ipc::WorkerStatus::default());
    let worker_task_id = RwSignal::new(String::new());
    let worker_interval_unit = RwSignal::new("minutes".to_string());
    let worker_busy = RwSignal::new(false);
    let worker_message = RwSignal::new(String::new());
    // Online workspaces use the public service. The bearer token is accepted
    // only by the native backend and is stored in the OS credential store.
    let online_service = RwSignal::new(crate::ipc::OnlineServiceSettings {
        base_url: "https://taskitty.urage.net".into(),
        has_token: false,
        remembered_email: None,
        remember_mode: "none".into(),
    });
    let online_url = RwSignal::new("https://taskitty.urage.net".to_string());
    let online_email = RwSignal::new(String::new());
    let online_password = RwSignal::new(String::new());
    let online_remember_mode = RwSignal::new("none".to_string());
    let online_workspaces = RwSignal::new(Vec::<crate::ipc::OnlineWorkspace>::new());
    let online_busy = RwSignal::new(false);
    let online_error = RwSignal::new(String::new());
    let attachment_migration_busy = RwSignal::new(false);
    let attachment_migration_result = RwSignal::new(String::new());
    let online_new_name = RwSignal::new(String::new());
    let online_source_workspace = RwSignal::new(String::new());
    let online_promote_name = RwSignal::new("Taskitty-Rust".to_string());
    Effect::new(move |_| {
        if online_source_workspace.get().is_empty() {
            if let Some(active_local) = m
                .workspaces
                .get()
                .into_iter()
                .find(|workspace| workspace.active && !workspace.online_cache)
            {
                online_source_workspace.set(active_local.path);
            }
        }
    });
    // Transport selected for the companion endpoint ("lan" or "tls"). While disabled this is
    // just a pending choice applied by the Enable button; while enabled, switching applies now.
    let companion_mode = RwSignal::new("lan".to_string());
    let apply_companion_mode = move |mode: &'static str| {
        let m2 = m;
        companion_busy.set(true);
        leptos::task::spawn_local(async move {
            match crate::ipc::companion_set_enabled(true, mode).await {
                Ok(s) => {
                    companion_mode.set(s.mode.clone());
                    companion.set(s);
                }
                Err(e) => set_status(m2, format!("could not update the companion endpoint: {e}")),
            }
            companion_busy.set(false);
        });
    };

    // Load the current server state and token when the overlay opens.
    leptos::task::spawn_local(async move {
        match crate::ipc::api_status().await {
            Ok(s) => status.set(s),
            Err(e) => server_error.set(format!("could not check the API server: {e}")),
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(snapshot) = crate::ipc::automation_worker_get().await {
            worker_interval_unit.set(if snapshot.config.interval_minutes % 1440 == 0 { "days" } else if snapshot.config.interval_minutes % 60 == 0 { "hours" } else { "minutes" }.into());
            worker_config.set(snapshot.config);
            worker_status.set(snapshot.status);
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::companion_status().await {
            Ok(s) => {
                companion_mode.set(s.mode.clone());
                companion.set(s);
            }
            Err(e) => set_status(m, format!("could not load the companion status: {e}")),
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::online_service_settings().await {
            Ok(settings) => {
                online_url.set(settings.base_url.clone());
                online_email.set(settings.remembered_email.clone().unwrap_or_default());
                online_remember_mode.set(settings.remember_mode.clone());
                online_service.set(settings.clone());
                if settings.has_token {
                    match crate::ipc::list_online_workspaces().await {
                        Ok(workspaces) => online_workspaces.set(workspaces),
                        Err(error) => online_error.set(error),
                    }
                } else if let Ok(Some(login)) = crate::ipc::online_saved_login(settings.base_url.clone()).await {
                    online_email.set(login.email);
                    online_password.set(login.password.unwrap_or_default());
                    online_remember_mode.set(login.remember_mode);
                }
            }
            Err(error) => online_error.set(error),
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::api_token().await {
            Ok(t) => token.set(t),
            Err(e) => set_status(m, format!("could not load the API token: {e}")),
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::native_voice_status().await {
            Ok(model_status) => {
                let _ = native_voice.try_set(model_status);
            }
            Err(error) => {
                let _ = native_voice_error.try_set(error);
            }
        }
    });
    leptos::task::spawn_local(async move {
        match crate::ipc::voice_llm_settings().await {
            Ok(settings) => {
                let _ = llm_provider.try_set(settings.provider);
                let _ = llm_base_url.try_set(settings.base_url);
                let _ = llm_model.try_set(settings.model);
                let _ = llm_has_api_key.try_set(settings.has_api_key);
            }
            Err(error) => {
                let _ = llm_error.try_set(error);
            }
        }
    });

    let start_action = move || {
        busy.set(true);
        leptos::task::spawn_local(async move {
            match crate::ipc::api_start().await {
                Ok(s) => {
                    status.set(s);
                    server_error.set(String::new());
                }
                Err(e) => server_error.set(format!("could not start the API server: {e}")),
            }
            busy.set(false);
        });
    };

    let stop_action = move || {
        busy.set(true);
        leptos::task::spawn_local(async move {
            match crate::ipc::api_stop().await {
                Ok(s) => {
                    status.set(s);
                    server_error.set(String::new());
                }
                Err(e) => server_error.set(format!("could not stop the API server: {e}")),
            }
            busy.set(false);
        });
    };

    let copy_action = move |_| {
        let text = token.get();
        leptos::task::spawn_local(async move {
            match crate::ipc::copy_to_clipboard(&text).await {
                Ok(()) => set_status(m, "API token copied to clipboard"),
                Err(e) => set_status(m, format!("could not copy the API token: {e}")),
            }
        });
    };

    let close = move |_| m.settings_open.set(false);

    view! {
        <div class="settings-backdrop" on:click=close>
            <section class="settings-panel" aria-label="Settings" on:click=move |ev| ev.stop_propagation()>
                <aside class="settings-nav">
                    <div class="settings-brand"><span class="settings-brand-mark"><img src={cat_logo_src()} alt="" /></span><div><strong>"Taskitty Settings"</strong><small>{move || m.active_workspace_name.get()}</small></div></div>
                    <div class="settings-tabs" role="tablist" aria-label="Settings sections">
                        <span>"APPLICATION"</span>
                        <button type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "general") class:active=move || active_tab.get() == "general" on:click=move |_| { active_tab.set("general"); active_subtab.set("theme"); }><span class="settings-tab-icon">"Aa"</span>"Appearance"</button>
                        <button type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "tasks") class:active=move || active_tab.get() == "tasks" on:click=move |_| { active_tab.set("tasks"); active_subtab.set("defaults"); }><span class="settings-tab-icon">"#"</span>"Tasks"</button>
                        <span>"INTEGRATIONS"</span>
                        <button class="settings-integration-tab" type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "voice") class:active=move || active_tab.get() == "voice" on:click=move |_| { active_tab.set("voice"); active_subtab.set("speech"); }><span class="settings-tab-icon"><Mic size=16 /></span>"Voice & AI"</button>
                        <button class="settings-integration-tab" type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "online") class:active=move || active_tab.get() == "online" on:click=move |_| { active_tab.set("online"); active_subtab.set("account"); }><span class="settings-tab-icon"><FolderKanban size=16 /></span>"Online workspaces"</button>
                        <button class="settings-integration-tab" type="button" role="tab" aria-selected=move || aria_state(active_tab.get() == "automation") class:active=move || active_tab.get() == "automation" on:click=move |_| { active_tab.set("automation"); active_subtab.set("worker"); }><span class="settings-tab-icon"><Network size=16 /></span>"Automation"</button>
                    </div>
                    <p class="settings-nav-note">"Preferences apply immediately and stay on this device."</p>
                </aside>

                <div class="settings-main">
                    <header class="settings-head view-header">
                        <div><span class="eyebrow">"APPLICATION SETTINGS"</span><h2>{move || if active_tab.get() == "general" { "Appearance" } else if active_tab.get() == "tasks" { "Tasks" } else if active_tab.get() == "voice" { "Voice & AI" } else if active_tab.get() == "online" { "Online workspaces" } else { "Automation API" }}</h2><p class="settings-head-summary">{move || if active_tab.get() == "voice" { "Capture ideas and tailor how Taskitty understands your voice." } else if active_tab.get() == "online" { "Sign in, choose a workspace, and manage its local cache." } else if active_tab.get() == "automation" { "Connect local tools and pair your Android companion." } else { "Make Taskitty work the way you do." }}</p></div>
                        <button class="icon-btn settings-close" type="button" title="Close settings" aria-label="Close settings" on:click=close><X size=19 /></button>
                    </header>

                    <nav class="settings-subtabs" role="tablist" aria-label="Settings categories">
                        {move || match active_tab.get() {
                            "general" => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "theme" aria-selected=move || aria_state(active_subtab.get() == "theme") on:click=move |_| active_subtab.set("theme")><Palette size=15 />"Theme"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "branding" aria-selected=move || aria_state(active_subtab.get() == "branding") on:click=move |_| active_subtab.set("branding")><Save size=15 />"Branding"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "colors" aria-selected=move || aria_state(active_subtab.get() == "colors") on:click=move |_| active_subtab.set("colors")><Lightbulb size=15 />"Colors"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "feedback" aria-selected=move || aria_state(active_subtab.get() == "feedback") on:click=move |_| active_subtab.set("feedback")><Settings size=15 />"Feedback"</button>
                            }.into_any(),
                            "tasks" => view! {
                                <button type="button" role="tab" class="active" aria-selected="true"><Tag size=15 />"Task defaults"</button>
                            }.into_any(),
                            "voice" => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "speech" aria-selected=move || aria_state(active_subtab.get() == "speech") on:click=move |_| active_subtab.set("speech")><Mic size=15 />"Speech"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "commands" aria-selected=move || aria_state(active_subtab.get() == "commands") on:click=move |_| active_subtab.set("commands")><Lightbulb size=15 />"Commands"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "comfyui" aria-selected=move || aria_state(active_subtab.get() == "comfyui") on:click=move |_| active_subtab.set("comfyui")><Network size=15 />"ComfyUI"</button>
                            }.into_any(),
                            "online" => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "account" aria-selected=move || aria_state(active_subtab.get() == "account") on:click=move |_| active_subtab.set("account")><FolderKanban size=15 />"Account"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "workspaces" aria-selected=move || aria_state(active_subtab.get() == "workspaces") on:click=move |_| active_subtab.set("workspaces")><Folder size=15 />"Workspaces"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "storage" aria-selected=move || aria_state(active_subtab.get() == "storage") on:click=move |_| active_subtab.set("storage")><FileText size=15 />"Storage"</button>
                            }.into_any(),
                            _ => view! {
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "worker" aria-selected=move || aria_state(active_subtab.get() == "worker") on:click=move |_| active_subtab.set("worker")><GitBranch size=15 />"Worker"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "server" aria-selected=move || aria_state(active_subtab.get() == "server") on:click=move |_| active_subtab.set("server")><Network size=15 />"Local API"</button>
                                <button type="button" role="tab" class:active=move || active_subtab.get() == "companion" aria-selected=move || aria_state(active_subtab.get() == "companion") on:click=move |_| active_subtab.set("companion")><GitBranch size=15 />"Companion"</button>
                            }.into_any(),
                        }}
                    </nav>

                    <div class="settings-content" data-settings-tab=move || active_tab.get() data-settings-subtab=move || active_subtab.get()>
                        <div class:hidden=move || active_tab.get() != "general">
                            <section class="settings-section settings-appearance">
                                <header><div><h3>"Theme"</h3><p class="muted">"Choose the palette used across every Taskitty workspace."</p></div><span class="settings-live-badge">"Live preview"</span></header>
                                <div class="theme-card-grid">
                                    {THEME_OPTIONS.iter().map(|(key, label)| {
                                        let selected_key = (*key).to_string();
                                        let click_key = selected_key.clone();
                                        view! {
                                            <button class="theme-card" class:active=move || m.theme.get() == selected_key type="button" on:click=move |_| m.theme.set(click_key.clone())>
                                                <span class=format!("theme-preview {}", *key)><i></i><b></b><em></em></span>
                                                <strong>{(*label).to_string()}</strong>
                                                <small>{match *key { "taskitty" => "Warm and sunny", "taskitty2" => "Fresh and airy", "paper" => "Bright and crisp", "taskitty-orange" => "Bold and warm", "taskitty-purple" => "Soft and dreamy", "taskitty-green" => "Fresh and lively", _ => "Low-light focused" }}</small>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>

                            <section class="settings-section settings-dark-mode">
                                <header><div><h3>"Dark mode"</h3><p class="muted">"Derives a dark palette from the active theme — one toggle instead of separate dark themes."</p></div></header>
                                <button class="dark-toggle-row" type="button" aria-pressed=move || aria_state(m.dark_mode.get()) on:click=move |_| m.dark_mode.update(|d| *d = !*d)>
                                    <span class="dark-toggle-icon">{move || if m.dark_mode.get() { view! { <Sun size=18 /> }.into_any() } else { view! { <Moon size=18 /> }.into_any() }}</span>
                                    <span class="dark-toggle-copy"><strong>"Dark mode"</strong><small>{move || if m.dark_mode.get() { "On — surfaces derive from the active theme" } else { "Off — light palette of the active theme" }}</small></span>
                                    <span class="dark-switch" aria-hidden="true"></span>
                                </button>
                            </section>
                            <section class="settings-section settings-wordmark">
                                <header><div><h3>"Wordmark"</h3><p class="muted">"Choose which Taskitty logo appears in the sidebar. Auto follows the active theme."</p></div></header>
                                <div class="wordmark-picker">
                                    {WORDMARK_OPTIONS.iter().map(|(key, label)| {
                                        let selected_key = (*key).to_string();
                                        let click_key = selected_key.clone();
                                        let preview_key = (*key).to_string();
                                        view! {
                                            <button class="wordmark-option" class:active=move || m.wordmark.get() == selected_key type="button" on:click=move |_| m.wordmark.set(click_key.clone())>
                                                <span class="wordmark-preview"><img alt="" src=move || if preview_key == "auto" { taskitty_wordmark_src(&m.theme.get(), "auto") } else { taskitty_wordmark_src("taskitty", &preview_key) } /></span>
                                                <strong>{(*label).to_string()}</strong>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>
                            // Notification style (card 125): Kitty Notifications is the default —
                            // the toast shows the sidekitty speaking the message from a speech
                            // bubble; Classic keeps the plain text-only card.
                            <section class="settings-section settings-notifications">
                                <header><div><h3>"Notifications"</h3><p class="muted">"How status toasts appear. Kitty shows the sidekitty speaking the message from a speech bubble; Classic keeps the plain text-only card."</p></div></header>
                                <div class="notification-picker">
                                    {NOTIFICATION_OPTIONS.iter().map(|(key, label)| {
                                        let selected_key = (*key).to_string();
                                        let click_key = selected_key.clone();
                                        view! {
                                            <button class="notification-option" class:active=move || m.notification_style.get() == selected_key type="button" on:click=move |_| m.notification_style.set(click_key.clone())>
                                                {if *key == "kitty" {
                                                    view! { <span class="notification-preview"><img alt="" src={sidekitty_src()} /></span> }.into_any()
                                                } else {
                                                    view! { <span class="notification-preview notification-preview-classic"><i></i><i></i></span> }.into_any()
                                                }}
                                                <strong>{(*label).to_string()}</strong>
                                            </button>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>
                            <section class="settings-section settings-accent">
                                <header><div><h3>"Accent color"</h3><p class="muted">"Override the action color for the current theme. Each theme remembers its own choice."</p></div></header>
                                <div class="accent-picker">
                                    {ACCENT_PRESETS.iter().map(|(color, name)| {
                                        let preset = (*color).to_string();
                                        let preset_name = (*name).to_string();
                                        let active_preset = preset.clone();
                                        view! {
                                            <button type="button" class="accent-swatch" title={preset_name.clone()} aria-label=format!("Accent color: {preset_name}") style=format!("background:{preset};color:{preset}") class:active=move || m.accent_overrides.get().get(&m.theme.get()).map(|c| c.to_lowercase()) == Some(active_preset.to_lowercase()) on:click=move |_| set_accent_override(m, preset.clone()) />
                                        }
                                    }).collect_view()}
                                    <button class=move || if m.accent_overrides.get().contains_key(&m.theme.get()) { "accent-default" } else { "accent-default active" } type="button" title="Use the theme's built-in accent" on:click=move |_| clear_accent_override(m)>"Default"</button>
                                    <label class="accent-custom"><input type="color" prop:value=move || effective_accent(&m.theme.get(), &m.accent_overrides.get()) on:change=move |ev| { let color = event_target_value(&ev); if color.starts_with('#') && color.len() == 7 { set_accent_override(m, color.to_lowercase()); } } /><span>"Custom"</span></label>
                                </div>
                            </section>
                            <section class="settings-section settings-header-text">
                                <header><div><h3>"Header text"</h3><p class="muted">"Color of board and view titles on the colored shell. Each theme remembers its own choice."</p></div></header>
                                <div class="accent-picker header-text-picker">
                                    {HEADER_TEXT_PRESETS.iter().map(|(color, name)| {
                                        let preset = (*color).to_string();
                                        let preset_name = (*name).to_string();
                                        let active_preset = preset.clone();
                                        view! {
                                            <button type="button" class="accent-swatch" title={preset_name.clone()} aria-label=format!("Header text: {preset_name}") style=format!("background:{preset};color:{preset}") class:active=move || m.header_text_overrides.get().get(&m.theme.get()).map(|c| c.to_lowercase()) == Some(active_preset.to_lowercase()) on:click=move |_| set_header_text_override(m, preset.clone()) />
                                        }
                                    }).collect_view()}
                                    <button class=move || if m.header_text_overrides.get().contains_key(&m.theme.get()) { "accent-default" } else { "accent-default active" } type="button" title="Use the theme's built-in header text color" on:click=move |_| clear_header_text_override(m)>"Default"</button>
                                    <label class="accent-custom"><input type="color" prop:value=move || effective_header_text(&m.theme.get(), &m.header_text_overrides.get()) on:change=move |ev| { let color = event_target_value(&ev); if color.starts_with('#') && color.len() == 7 { set_header_text_override(m, color.to_lowercase()); } } /><span>"Custom"</span></label>
                                </div>
                            </section>
                            <section class="settings-section settings-context">
                                <header><div><h3>"Current workspace"</h3><p class="muted">"Visual preferences apply without changing workspace data."</p></div></header>
                                <div class="settings-context-row"><span class="settings-context-icon"><FolderKanban size=20 /></span><div><strong>{move || m.active_workspace_name.get()}</strong><small>"Active Taskitty database"</small></div><span class="settings-safe">"Data untouched"</span></div>
                            </section>
                        </div>

                        <div class="settings-tasks-grid" class:hidden=move || active_tab.get() != "tasks">
                            <section class="settings-section settings-auto-tags">
                                <header><div><h3>"Tag suggestions"</h3><p class="muted">"When a task is saved, tags whose names appear in its text are assigned automatically. Boards can switch the option off per board."</p></div></header>
                                <button class="dark-toggle-row tasks-toggle-row" type="button" aria-pressed=move || aria_state(m.auto_assign_tags_ws.get()) on:click=move |_| m.auto_assign_tags_ws.update(|v| *v = !*v)>
                                    <span class="dark-toggle-icon"><Tag size=18 /></span>
                                    <span class="dark-toggle-copy"><strong>"Auto-assign suggested tags"</strong><small>{move || if m.auto_assign_tags_ws.get() { "On — matching tags are added when a task is saved" } else { "Off — suggestions stay manual in the editor" }}</small></span>
                                    <span class="dark-switch" aria-hidden="true"></span>
                                </button>
                            </section>
                        </div>

                        <div class="settings-api-grid settings-integration-grid settings-voice-grid" class:hidden=move || active_tab.get() != "voice">
                            <div class="settings-integration-hero"><span class="settings-integration-hero-icon"><Mic size=23 /></span><div><span class="eyebrow">"VOICE & AI"</span><h3>"Speak naturally, stay in control"</h3><p>"Transcribe locally with Whisper, choose a voice command provider, and add optional speech feedback."</p></div><span class="settings-integration-hero-status">"Local by default"</span></div>
                            <section class="settings-section settings-server-card settings-integration-primary">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Mic size=18 /></span><div><h3>"Voice engine"</h3><p class="muted">"Native Whisper and Kokoro run inside Taskitty. ComfyUI is retained as an optional transcription backend."</p></div></div><span class=move || if voice_backend.get() == "native" { "settings-live-badge" } else { "settings-private" }>{move || if voice_backend.get() == "native" { "Default" } else { "Optional" }}</span></header>
                                <label class="field"><span>"Speech-to-text backend"</span><select class="text" prop:value=move || voice_backend.get() on:change=move |ev| { let backend = event_target_value(&ev); save_voice_backend(&backend); voice_backend.set(backend); }><option value="native">"Native local (Whisper)"</option><option value="comfyui">"ComfyUI server"</option></select></label>
                                <button class="dark-toggle-row tasks-toggle-row" type="button" aria-pressed=move || aria_state(spoken_confirmations.get()) on:click=move |_| { spoken_confirmations.update(|enabled| *enabled = !*enabled); save_spoken_voice_confirmations(spoken_confirmations.get_untracked()); }>
                                    <span class="dark-toggle-icon">"♪"</span>
                                    <span class="dark-toggle-copy"><strong>"Spoken confirmation"</strong><small>{move || if spoken_confirmations.get() { "On — Kokoro reads back a short confirmation" } else { "Off — transcription stays silent" }}</small></span>
                                    <span class="dark-switch" aria-hidden="true"></span>
                                </button>
                            </section>
                            <section class="settings-section settings-server-card settings-speech-models">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Settings size=18 /></span><div><h3>"Local models"</h3><p class="muted">"Stored outside your Taskitty databases and loaded only for voice actions."</p></div></div><div class=move || if native_voice.get().ready { "api-status on" } else { "api-status off" }><span class=move || if native_voice.get().ready { "api-dot on" } else { "api-dot off" }></span><strong>{move || if native_voice.get().ready { "Installed" } else { "Not installed" }}</strong></div></header>
                                <div class="settings-server-detail"><div><span>"WHISPER"</span><strong>{move || if native_voice.get().whisper_ready { "large-v3-turbo ready" } else { "large-v3-turbo missing" }}</strong></div><div><span>"KOKORO"</span><strong>{move || if native_voice.get().kokoro_ready { "int8 + af_heart ready" } else { "int8 + voice missing" }}</strong></div></div>
                                <p class="muted">{move || if native_voice.get().models_dir.is_empty() { "Checking the local model folder…".to_string() } else { format!("Model folder: {}", native_voice.get().models_dir) }}</p>
                                {move || (!native_voice_error.get().is_empty()).then(|| view! { <p class="settings-error">{native_voice_error.get()}</p> })}
                                <button class="btn primary" type="button" disabled=move || native_installing.get() || native_voice.get().ready on:click=move |_| {
                                    if !confirm("Download the native Whisper large-v3-turbo and Kokoro int8 models? This uses about 1.7 GB of network and disk space.") { return; }
                                    native_installing.set(true);
                                    native_voice_error.set(String::new());
                                    leptos::task::spawn_local(async move {
                                        match crate::ipc::install_native_voice_models().await {
                                            Ok(model_status) => { let _ = native_voice.try_set(model_status); set_status(m, "Native voice models installed"); }
                                            Err(error) => { let _ = native_voice_error.try_set(error); }
                                        }
                                        let _ = native_installing.try_set(false);
                                    });
                                }>{move || if native_installing.get() { "Downloading…" } else if native_voice.get().ready { "Models installed" } else { "Install native models (~1.7 GB)" }}</button>
                            </section>
                            <section class="settings-section settings-server-card settings-llm-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Lightbulb size=18 /></span><div><h3>"Voice command LLM"</h3><p class="muted">"Optionally turns natural speech into a card-title draft. The draft is always shown for review before creation."</p></div></div><span class=move || if llm_provider.get() == "rules" { "settings-live-badge" } else { "settings-private" }>{move || if llm_provider.get() == "rules" { "Offline" } else { "Opt-in" }}</span></header>
                                <label class="field">
                                    <span>"Provider"</span>
                                    <select class="text" aria-label="Voice command LLM provider" prop:value=move || llm_provider.get() on:change=move |ev| {
                                        let provider = event_target_value(&ev);
                                        let old_url = llm_base_url.get_untracked();
                                        llm_provider.set(provider.clone());
                                        llm_models.set(Vec::new());
                                        llm_message.set(String::new());
                                        if provider == "ollama" && (old_url.is_empty() || old_url.contains("1234") || old_url.contains("api.openai.com")) {
                                            llm_base_url.set("http://127.0.0.1:11434".into());
                                            llm_model.set("qwen3:8b".into());
                                        } else if provider == "openai-compatible" && (old_url.is_empty() || old_url.contains("11434")) {
                                            llm_base_url.set("http://127.0.0.1:1234/v1".into());
                                            llm_model.set(String::new());
                                        }
                                    }>
                                        <option value="rules">"Built-in command rules"</option>
                                        <option value="ollama">"Ollama (local)"</option>
                                        <option value="openai-compatible">"OpenAI-compatible"</option>
                                    </select>
                                </label>
                                <div class:hidden=move || llm_provider.get() == "rules">
                                    <label class="field"><span>"Base URL"</span><input class="text" type="url" aria-label="Voice LLM base URL" prop:value=move || llm_base_url.get() on:input=move |ev| llm_base_url.set(event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Model"</span><input class="text" list="voice-llm-models" aria-label="Voice LLM model" prop:value=move || llm_model.get() on:input=move |ev| llm_model.set(event_target_value(&ev)) /><datalist id="voice-llm-models">{move || llm_models.get().into_iter().map(|model| view! { <option value=model></option> }).collect::<Vec<_>>()}</datalist></label>
                                    <label class="field"><span>"API key (optional for local servers)"</span><input class="text" type="password" autocomplete="off" aria-label="Voice LLM API key" placeholder=move || if llm_has_api_key.get() { "Saved in Windows Credential Manager" } else { "Not set" } prop:value=move || llm_api_key.get() on:input=move |ev| llm_api_key.set(event_target_value(&ev)) /></label>
                                </div>
                                <p class="muted">{move || if llm_provider.get() == "rules" { "No network calls. Supports commands such as 'Create a card called Buy milk'.".to_string() } else if llm_provider.get() == "ollama" { "Task text is sent only to the Ollama URL above.".to_string() } else { "Task text is sent only to the configured compatible API. Keys are never stored in the WebView.".to_string() }}</p>
                                {move || (!llm_message.get().is_empty()).then(|| view! { <p class="settings-success">{llm_message.get()}</p> })}
                                {move || (!llm_error.get().is_empty()).then(|| view! { <p class="settings-error">{llm_error.get()}</p> })}
                                <div class="row settings-llm-actions">
                                    <button class="btn primary" type="button" disabled=move || llm_busy.get() on:click=move |_| {
                                        llm_busy.set(true); llm_error.set(String::new()); llm_message.set(String::new());
                                        let key = llm_api_key.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            match crate::ipc::save_voice_llm_settings(llm_provider.get_untracked(), llm_base_url.get_untracked(), llm_model.get_untracked(), (!key.is_empty()).then_some(key)).await {
                                                Ok(settings) => { llm_has_api_key.set(settings.has_api_key); llm_api_key.set(String::new()); llm_message.set("Provider settings saved".into()); }
                                                Err(error) => llm_error.set(error),
                                            }
                                            llm_busy.set(false);
                                        });
                                    }>{move || if llm_busy.get() { "Working..." } else { "Save provider" }}</button>
                                    <button class="btn" type="button" disabled=move || llm_busy.get() || llm_provider.get() == "rules" on:click=move |_| {
                                        llm_busy.set(true); llm_error.set(String::new()); llm_message.set(String::new());
                                        let key = llm_api_key.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            match crate::ipc::save_voice_llm_settings(llm_provider.get_untracked(), llm_base_url.get_untracked(), llm_model.get_untracked(), (!key.is_empty()).then_some(key)).await {
                                                Ok(settings) => {
                                                    llm_has_api_key.set(settings.has_api_key); llm_api_key.set(String::new());
                                                    match crate::ipc::list_voice_llm_models().await { Ok(models) => { let count = models.len(); llm_models.set(models); llm_message.set(format!("Found {count} available models")); }, Err(error) => llm_error.set(error) }
                                                }
                                                Err(error) => llm_error.set(error),
                                            }
                                            llm_busy.set(false);
                                        });
                                    }>"Refresh models"</button>
                                    <button class="btn" type="button" disabled=move || llm_busy.get() on:click=move |_| {
                                        llm_busy.set(true); llm_error.set(String::new()); llm_message.set(String::new());
                                        let key = llm_api_key.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            match crate::ipc::save_voice_llm_settings(llm_provider.get_untracked(), llm_base_url.get_untracked(), llm_model.get_untracked(), (!key.is_empty()).then_some(key)).await {
                                                Ok(settings) => {
                                                    llm_has_api_key.set(settings.has_api_key); llm_api_key.set(String::new());
                                                    match crate::ipc::test_voice_llm_provider().await { Ok(message) => llm_message.set(message), Err(error) => llm_error.set(error) }
                                                }
                                                Err(error) => llm_error.set(error),
                                            }
                                            llm_busy.set(false);
                                        });
                                    }>"Test"</button>
                                    {move || llm_has_api_key.get().then(|| view! {
                                        <button class="btn" type="button" disabled=move || llm_busy.get() on:click=move |_| {
                                            llm_busy.set(true); llm_error.set(String::new());
                                            leptos::task::spawn_local(async move {
                                                match crate::ipc::clear_voice_llm_api_key().await {
                                                    Ok(settings) => { llm_has_api_key.set(settings.has_api_key); llm_message.set("Saved API key removed".into()); }
                                                    Err(error) => llm_error.set(error),
                                                }
                                                llm_busy.set(false);
                                            });
                                        }>"Clear saved key"</button>
                                    })}
                                </div>
                            </section>
                            <section class="settings-section settings-server-card settings-comfyui-config">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Mic size=18 /></span><div><h3>"ComfyUI transcription"</h3><p class="muted">"Optional fallback. Recorded task audio is sent only when ComfyUI is selected and you choose Transcribe."</p></div></div></header>
                                <label class="field"><span>"ComfyUI URL"</span><input class="text" type="url" prop:value=move || comfyui_url.get() on:input=move |ev| { let url = event_target_value(&ev); comfyui_url.set(url.clone()); save_comfyui_url(&url); } /></label>
                                <p class="muted">"Default: http://127.0.0.1:8188. This setting stays on this device."</p>
                            </section>
                            <section class="settings-section settings-server-card settings-comfyui-discovery">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Network size=18 /></span><div><h3>"Find ComfyUI on your network"</h3><p class="muted">"Explicitly probes port 8188 in one /24 network; it never runs automatically."</p></div></div></header>
                                <div class="row"><input class="text" aria-label="Network prefix" placeholder="192.168.1" prop:value=move || scan_prefix.get() on:input=move |ev| scan_prefix.set(event_target_value(&ev)) /><button class="btn" type="button" disabled=move || scan_busy.get() on:click=move |_| { let prefix = scan_prefix.get_untracked(); scan_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::scan_comfyui_instances(prefix).await { Ok(found) => scan_results.set(found), Err(error) => set_status(m, format!("ComfyUI scan failed: {error}")), } scan_busy.set(false); }); }>{move || if scan_busy.get() { "Scanning…" } else { "Scan network" }}</button></div>
                                {move || scan_results.get().into_iter().map(|endpoint| { let value = endpoint.clone(); view! { <button class="settings-context-row" type="button" on:click=move |_| { comfyui_url.set(value.clone()); save_comfyui_url(&value); }><span class="settings-context-icon">"<>"</span><div><strong>{endpoint}</strong><small>"Use this ComfyUI instance"</small></div></button> } }).collect::<Vec<_>>()}
                            </section>
                        </div>

                        <div class="settings-api-grid settings-integration-grid settings-online-grid" class:hidden=move || active_tab.get() != "online">
                            <div class="settings-integration-hero"><span class="settings-integration-hero-icon"><FolderKanban size=23 /></span><div><span class="eyebrow">"WORKSPACE OWNERSHIP"</span><h3>"Your local workspace stays primary"</h3><p>"Normalize legacy local caches first; shared-service sync is optional and never replaces your SQLite source."</p></div><span class="settings-integration-hero-status" class:connected=move || online_service.get().has_token>{move || if online_service.get().has_token { "Shared service connected" } else { "Local-only mode" }}</span></div>
                            <section class="settings-section settings-online-card settings-online-attachment-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><FileText size=18 /></span><div><h3>"Attachment storage"</h3><p class="muted">"Move legacy SQLite attachment bytes into verified files beside a local source workspace. A backup is created first. Online caches remain read-only for this migration until managed attachment upload is available."</p></div></div></header>
                                <button class="btn" type="button" disabled=move || attachment_migration_busy.get() || m.workspaces.get().into_iter().find(|workspace| workspace.active).is_some_and(|workspace| workspace.online_cache) on:click=move |_| {
                                    if !web_sys::window().and_then(|w| w.confirm_with_message("Create a SQLite backup and migrate this workspace's embedded attachments to filesystem objects?").ok()).unwrap_or(false) { return; }
                                    attachment_migration_busy.set(true); attachment_migration_result.set(String::new());
                                    leptos::task::spawn_local(async move {
                                        match crate::ipc::migrate_attachments_to_filesystem().await {
                                            Ok(result) => attachment_migration_result.set(format!("Migrated {} attachment(s). Backup: {}", result.migrated, result.backup_path)),
                                            Err(error) => attachment_migration_result.set(format!("Migration failed: {error}")),
                                        }
                                        attachment_migration_busy.set(false);
                                    });
                                }>{move || if attachment_migration_busy.get() { "Migrating…" } else { "Migrate attachments to filesystem" }}</button>
                                {move || m.workspaces.get().into_iter().find(|workspace| workspace.active).is_some_and(|workspace| workspace.online_cache).then(|| view! { <p class="muted">"This open workspace is an online cache. Switch to its registered local source first, migrate there, and do not push that source until managed attachment sync is released."</p> })}
                                {move || (!attachment_migration_result.get().is_empty()).then(|| view! { <p class="muted">{attachment_migration_result.get()}</p> })}
                            </section>
                            <section class="settings-section settings-server-card settings-online-card settings-integration-primary settings-online-account-card">
                                <header>
                                    <div class="settings-card-heading">
                                        <span class="settings-card-icon"><FolderKanban size=18 /></span>
                                        <div>
                                            <h3>"Account & service"</h3>
                                            <p class="muted">"Sign in with your Taskitty account. Tokens and saved sign-in details are encrypted in your operating system credential store."</p>
                                        </div>
                                    </div>
                                    <span class=move || if online_service.get().has_token { "settings-safe" } else { "settings-private" }>
                                        {move || if online_service.get().has_token { "Signed in" } else { "Not connected" }}
                                    </span>
                                </header>
                                <label class="field">
                                    <span>"Service URL"</span>
                                    <input class="text" type="url" placeholder="https://taskitty.urage.net"
                                        prop:disabled=move || online_service.get().has_token
                                        prop:value=move || online_url.get()
                                        on:input=move |ev| online_url.set(event_target_value(&ev)) />
                                </label>
                                {move || if online_service.get().has_token {
                                    let account = online_email.get();
                                    view! {
                                        <div class="settings-online-signedin">
                                            <p>{if account.trim().is_empty() { "You are signed in.".to_string() } else { format!("Signed in as {account}") }}</p>
                                            <div class="settings-online-actions">
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::logout_online_service().await {
                                                            Ok(settings) => {
                                                                online_service.set(settings.clone());
                                                                online_url.set(settings.base_url.clone());
                                                                online_email.set(settings.remembered_email.clone().unwrap_or_default());
                                                                online_remember_mode.set(settings.remember_mode.clone());
                                                                online_password.set(String::new());
                                                                online_workspaces.set(Vec::new());
                                                                if let Ok(Some(login)) = crate::ipc::online_saved_login(settings.base_url).await {
                                                                    online_email.set(login.email);
                                                                    online_password.set(login.password.unwrap_or_default());
                                                                    online_remember_mode.set(login.remember_mode);
                                                                }
                                                            }
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }>{move || if online_busy.get() { "Signing out…" } else { "Sign out on this device" }}</button>
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::list_online_workspaces().await {
                                                            Ok(items) => online_workspaces.set(items),
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }>{move || if online_busy.get() { "Loading…" } else { "Refresh workspaces" }}</button>
                                            </div>
                                        </div>
                                    }.into_any()
                                } else {
                                    view! {
                                        <div class="settings-online-signin">
                                            <label class="field">
                                                <span>"Account email"</span>
                                                <input class="text" type="email" autocomplete="username" placeholder="you@example.com"
                                                    prop:value=move || online_email.get()
                                                    on:input=move |ev| online_email.set(event_target_value(&ev)) />
                                            </label>
                                            <label class="field">
                                                <span>"Account password"</span>
                                                <input class="text" type="password" autocomplete="current-password" placeholder="Enter your password"
                                                    prop:value=move || online_password.get()
                                                    on:input=move |ev| online_password.set(event_target_value(&ev)) />
                                            </label>
                                            <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                let url = online_url.get_untracked();
                                                let email = online_email.get_untracked();
                                                let password = online_password.get_untracked();
                                                let remember_mode = online_remember_mode.get_untracked();
                                                online_busy.set(true);
                                                online_error.set(String::new());
                                                leptos::task::spawn_local(async move {
                                                    match crate::ipc::login_online_service(url, email.clone(), password, remember_mode).await {
                                                        Ok(settings) => {
                                                            online_service.set(settings.clone());
                                                            online_url.set(settings.base_url);
                                                            online_email.set(settings.remembered_email.unwrap_or(email));
                                                            online_password.set(String::new());
                                                            online_remember_mode.set(settings.remember_mode);
                                                            match crate::ipc::list_online_workspaces().await {
                                                                Ok(items) => online_workspaces.set(items),
                                                                Err(error) => online_error.set(error),
                                                            }
                                                        }
                                                        Err(error) => online_error.set(error),
                                                    }
                                                    online_busy.set(false);
                                                });
                                            }>{move || if online_busy.get() { "Signing in…" } else { "Sign in" }}</button>
                                        </div>
                                        <label class="field settings-online-remember">
                                            <span>"Remember on this device"</span>
                                            <select class="text" prop:value=move || online_remember_mode.get()
                                                on:change=move |ev| online_remember_mode.set(event_target_value(&ev))>
                                                <option value="none">"Don't save sign-in details"</option>
                                                <option value="email">"Email only"</option>
                                                <option value="email_password">"Email and password"</option>
                                            </select>
                                            <small class="muted">"Saved details are encrypted by your operating system credential store."</small>
                                        </label>
                                    }.into_any()
                                }}
                                {move || (!online_error.get().is_empty()).then(|| view! { <p class="settings-online-error">{online_error.get()}</p> })}
                            </section>
                            <section class="settings-section settings-online-card settings-online-workspaces-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><FolderKanban size=18 /></span><div><h3>"Local source & optional sharing"</h3><p class="muted">"A normal registered SQLite workspace is the source you own. You may optionally create or open a shared copy without moving or deleting that source."</p></div></div></header>
                                <label class="field"><span>"New shared workspace name"</span><input class="text" placeholder="Shared project" prop:value=move || online_new_name.get() on:input=move |ev| online_new_name.set(event_target_value(&ev)) /></label>
                                <label class="field"><span>"Local workspace to sync"</span><select class="text" prop:value=move || online_source_workspace.get() on:change=move |ev| online_source_workspace.set(event_target_value(&ev))><option value="">"Choose a local workspace…"</option>{move || { let remote_ids = online_workspaces.get().into_iter().map(|remote| remote.id).collect::<std::collections::HashSet<_>>(); m.workspaces.get().into_iter().filter(|workspace| !workspace.online_cache || workspace.path.rsplit(['\\', '/']).next().and_then(|name| name.strip_suffix(".sqlite")).is_some_and(|id| !remote_ids.contains(id))).map(|workspace| { let path = workspace.path.clone(); let label = if workspace.active { format!("{} (currently open)", workspace.name) } else if workspace.online_cache { format!("{} (deleted online copy — can recreate)", workspace.name) } else { workspace.name }; view! { <option value=path>{label}</option> } }).collect_view()}}</select><small class="muted">"The selected registered local SQLite workspace is copied to the shared service; it is not deleted or moved. A deleted online cache is eligible only after the service confirms that its old remote workspace is gone."</small></label>
                                <button class="btn primary" type="button" disabled=move || online_busy.get() || !online_service.get().has_token on:click=move |_| { let name = online_new_name.get_untracked(); let source = online_source_workspace.get_untracked(); if name.trim().is_empty() { online_error.set("enter a name for the online workspace".into()); return; } if source.trim().is_empty() { online_error.set("choose a local workspace to sync".into()); return; } online_busy.set(true); online_error.set(String::new()); leptos::task::spawn_local(async move { match crate::ipc::create_online_workspace(name.clone(), source).await { Ok(_) => { online_new_name.set(String::new()); refresh_workspaces(m).await; reload_workspace_data(m).await; match crate::ipc::list_online_workspaces().await { Ok(items) => online_workspaces.set(items), Err(error) => online_error.set(error), } set_status(m, format!("created and opened shared workspace: {name}")); }, Err(error) => online_error.set(error), } online_busy.set(false); }); }>{move || if online_busy.get() { "Creating…" } else { "Create shared copy from this local workspace" }}</button>
                                <div class="settings-online-mode"><span class="settings-private">"Local"</span><span>"Work offline with any registered SQLite workspace."</span></div>
                                <div class="settings-online-mode"><span class="settings-safe">"Online"</span><span>"Choose a shared workspace below to use its local synchronized cache."</span></div>
                                <div class="online-workspace-control-center">
                                    {move || {
                                        let managed_caches = m.workspaces.get().into_iter().filter_map(|workspace| {
                                            let id = workspace.path.rsplit(['\\', '/']).next()?.strip_suffix(".sqlite")?.to_string();
                                            workspace.online_cache.then_some((workspace, id))
                                        }).collect::<Vec<_>>();
                                        if managed_caches.is_empty() { return ().into_any(); }
                                        view! {
                                            <section class="online-workspace-control-card online-workspace-recovery-card">
                                                <header class="online-workspace-control-head"><div><span class="eyebrow">"LOCAL SOURCE OWNERSHIP"</span><h4>"Give this local workspace its real name"</h4><p>"The online-workspaces folder is only legacy local storage. Promote this database so its folder name no longer suggests a remote source of truth."</p></div><span class="settings-private">"Local source"</span></header>
                                                <div class="online-workspace-source-note"><Folder size=15 /><span>"Promotion is entirely local: it creates a consistent SQLite copy and retains both the legacy cache and any older same-named database as recovery copies."</span></div>
                                                <label class="field"><span>"New local workspace name"</span><input class="text" prop:value=move || online_promote_name.get() on:input=move |ev| online_promote_name.set(event_target_value(&ev)) /></label>
                                                <div class="online-workspace-primary-actions">
                                                    {managed_caches.into_iter().map(|(workspace, id)| {
                                                        let workspace_name = workspace.name;
                                                        let button_label = workspace_name.clone();
                                                        let promote_id = id.clone();
                                                        view! { <button class="btn primary" type="button" disabled=move || online_busy.get() || online_promote_name.get().trim().is_empty() on:click=move |_| {
                                                            let workspace_name = workspace_name.clone();
                                                            let local_name = online_promote_name.get_untracked();
                                                            let confirmed = web_sys::window().and_then(|window| window.confirm_with_message(&format!("Make the local database “{workspace_name}” a normal workspace named “{local_name}”?\n\nThis is local only. If that name already exists, Taskitty will archive the old database beside it with a timestamp. It will not delete either database or the legacy cache.")).ok()).unwrap_or(false);
                                                            if !confirmed { return; }
                                                            online_busy.set(true); online_error.set(String::new());
                                                            let id = promote_id.clone();
                                                            leptos::task::spawn_local(async move {
                                                                match crate::ipc::promote_online_cache_to_local(id, local_name.clone(), true).await {
                                                                    Ok(workspace) => { refresh_workspaces(m).await; reload_workspace_data(m).await; set_status(m, format!("promoted {} as local workspace {}", workspace_name, workspace.name)); }
                                                                    Err(error) => online_error.set(error),
                                                                }
                                                                online_busy.set(false);
                                                            });
                                                        }><FolderKanban size=15 />{format!("Promote {} locally", button_label)}</button> }
                                                    }).collect_view()}
                                                </div>
                                            </section>
                                        }.into_any()
                                    }}
                                    <div class="online-workspace-explainer">
                                        <span class="online-workspace-explainer-icon"><FolderKanban size=18 /></span>
                                        <div><strong>"Choose the source before syncing"</strong><p>"A workspace opened from the service is a managed local cache. Its folder name is technical storage, not an ownership decision: Fetch checks the remote copy, Pull applies a newer remote copy only when it is safe, and Push publishes this device’s cache."</p></div>
                                    </div>
                                    {move || online_workspaces.get().into_iter().map(|workspace| {
                                        let id = workspace.id.clone();
                                        let name = workspace.name.clone();
                                        let fetch_id = id.clone();
                                        let fetch_name = name.clone();
                                        let pull_id = id.clone();
                                        let pull_name = name.clone();
                                        let delete_id = id.clone();
                                        let delete_name = name.clone();
                                        let can_delete = workspace.role.eq_ignore_ascii_case("owner");
                                        view! {
                                            <article class="online-workspace-control-card">
                                                <header class="online-workspace-control-head"><div><span class="eyebrow">"SHARED WORKSPACE"</span><h4>{workspace.name.clone()}</h4><p>{format!("Cloud revision {} · {} access", workspace.revision, workspace.role)}</p></div><span class="settings-safe">"Managed local cache"</span></header>
                                                <div class="online-workspace-source-note"><Network size=15 /><span>"This device keeps a full SQLite copy. Remote deletion never deletes that local copy."</span></div>
                                                <div class="online-workspace-primary-actions">
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    let id = id.clone();
                                                    let name = name.clone();
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::push_online_workspace(id).await {
                                                            Ok(updated) => {
                                                                match crate::ipc::list_online_workspaces().await {
                                                                    Ok(items) => online_workspaces.set(items),
                                                                    Err(error) => online_error.set(error),
                                                                }
                                                                set_status(m, format!("pushed {name} to revision {}", updated.revision));
                                                            }
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }><Network size=15 />"Push local changes"</button>
                                                <button class="btn" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    let id = fetch_id.clone();
                                                    let name = fetch_name.clone();
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::fetch_online_workspace(id).await {
                                                            Ok(status) => set_status(m, if status.remote_changed {
                                                                format!("{name}: remote revision {} is newer than local revision {} — pull when ready", status.workspace.revision, status.local_revision)
                                                            } else {
                                                                format!("{name}: already current at revision {}", status.local_revision)
                                                            }),
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }><Network size=15 />"Check remote"</button>
                                                <button class="btn primary" type="button" disabled=move || online_busy.get() on:click=move |_| {
                                                    online_busy.set(true);
                                                    online_error.set(String::new());
                                                    let id = pull_id.clone();
                                                    let name = pull_name.clone();
                                                    leptos::task::spawn_local(async move {
                                                        match crate::ipc::pull_online_workspace(id).await {
                                                            Ok(updated) => {
                                                                refresh_workspaces(m).await;
                                                                reload_workspace_data(m).await;
                                                                set_status(m, format!("pulled {name} at revision {}", updated.revision));
                                                            }
                                                            Err(error) => online_error.set(error),
                                                        }
                                                        online_busy.set(false);
                                                    });
                                                }><Check size=15 />"Pull remote changes"</button>
                                                </div>
                                                {can_delete.then(|| view! {
                                                    <details class="online-workspace-advanced"><summary><Ellipsis size=16 />"Advanced & destructive actions"</summary><div class="online-workspace-danger-zone"><div><CircleAlert size=18 /><div><strong>"Delete remote copy"</strong><p>"Permanently removes the hosted workspace only. This device’s managed SQLite copy remains available and can later be republished deliberately."</p></div></div>
                                                    <button class="btn danger" type="button" title="Permanently delete only the hosted workspace" disabled=move || online_busy.get() on:click=move |_| {
                                                        let confirmed = web_sys::window()
                                                            .and_then(|window| window.confirm_with_message(&format!("Delete the hosted workspace “{delete_name}” permanently?\n\nIts local SQLite workspace will be kept on this device. This cannot be undone on the server.")).ok())
                                                            .unwrap_or(false);
                                                        if !confirmed {
                                                            return;
                                                        }
                                                        online_busy.set(true);
                                                        online_error.set(String::new());
                                                        let id = delete_id.clone();
                                                        let name = delete_name.clone();
                                                        leptos::task::spawn_local(async move {
                                                            match crate::ipc::delete_online_workspace(id).await {
                                                                Ok(()) => {
                                                                    refresh_workspaces(m).await;
                                                                    match crate::ipc::list_online_workspaces().await {
                                                                        Ok(items) => online_workspaces.set(items),
                                                                        Err(error) => online_error.set(error),
                                                                    }
                                                                    set_status(m, format!("deleted hosted workspace {name}; local SQLite data was kept"));
                                                                }
                                                                Err(error) => online_error.set(error),
                                                            }
                                                            online_busy.set(false);
                                                        });
                                                    }><CircleAlert size=15 />"Delete remote copy"</button></div></details>
                                                })}
                                            </article>
                                        }
                                    }).collect_view()}
                                </div>
                            </section>
                        </div>

                        <div class="settings-api-grid settings-integration-grid settings-automation-grid" class:hidden=move || active_tab.get() != "automation">
                            <div class="settings-integration-hero"><span class="settings-integration-hero-icon"><Network size=23 /></span><div><span class="eyebrow">"AUTOMATION API"</span><h3>"Connect your tools safely"</h3><p>"Run a loopback API for scripts and pair a phone through the separate companion endpoint."</p></div><span class="settings-integration-hero-status" class:connected=move || status.get().running>{move || if status.get().running { "API running" } else { "API stopped" }}</span></div>
                            <section class="settings-section settings-worker-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><GitBranch size=18 /></span><div><h3>"Cline task worker"</h3><p class="muted">"Run one Taskitty task in its linked project. The local API server owns the schedule."</p></div></div><span class="settings-live-badge">{move || if worker_status.get().running { "Working" } else { "Idle" }}</span></header>
                                <div class="settings-worker-fields">
                                    <label class="field"><span>"Taskitty workspace"</span><select class="text" prop:value=move || worker_config.get().workspace on:change=move |ev| { let path = event_target_value(&ev); let project = m.workspaces.get_untracked().into_iter().find(|w| w.path == path).and_then(|w| w.project_dir).unwrap_or_default(); worker_config.update(|c| { c.workspace = path; c.project_dir = project; }); }><option value="">"Choose a workspace"</option>{move || m.workspaces.get().into_iter().map(|w| { let path = w.path.clone(); view! { <option value=path>{w.name}</option> } }).collect_view()}</select></label>
                                    <label class="field"><span>"Project directory"</span><input class="text" placeholder="C:\\Files\\github\\my-project" prop:value=move || worker_config.get().project_dir on:input=move |ev| worker_config.update(|c| c.project_dir = event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Cline provider"</span><input class="text" placeholder="lmstudio" prop:value=move || worker_config.get().provider on:input=move |ev| worker_config.update(|c| c.provider = event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Model"</span><input class="text" placeholder="unsloth/qwen3.8-27b" prop:value=move || worker_config.get().model on:input=move |ev| worker_config.update(|c| c.model = event_target_value(&ev)) /></label>
                                    <label class="field"><span>"Run every"</span><div class="settings-worker-interval"><input class="text" type="number" min="1" max="525600" prop:value=move || { let factor = match worker_interval_unit.get().as_str() { "days" => 1440, "hours" => 60, _ => 1 }; (worker_config.get().interval_minutes / factor).to_string() } on:input=move |ev| { if let Ok(amount) = event_target_value(&ev).parse::<u64>() { let factor = match worker_interval_unit.get_untracked().as_str() { "days" => 1440, "hours" => 60, _ => 1 }; worker_config.update(|c| c.interval_minutes = amount.saturating_mul(factor)); } } /><select class="text" prop:value=move || worker_interval_unit.get() on:change=move |ev| { let unit = event_target_value(&ev); let factor = match unit.as_str() { "days" => 1440, "hours" => 60, _ => 1 }; worker_interval_unit.set(unit); worker_config.update(|c| c.interval_minutes = c.interval_minutes.max(factor).div_ceil(factor) * factor); }><option value="minutes">"Minutes"</option><option value="hours">"Hours"</option><option value="days">"Days"</option></select></div></label>
                                </div>
                                <div class="settings-worker-options"><label><input type="checkbox" prop:checked=move || worker_config.get().schedule_enabled on:change=move |ev| worker_config.update(|c| c.schedule_enabled = event_target_checked(&ev)) /><span>"Enable interval schedule"</span></label><label><input type="checkbox" prop:checked=move || worker_config.get().auto_approve on:change=move |ev| worker_config.update(|c| c.auto_approve = event_target_checked(&ev)) /><span>"Auto approve Cline actions"</span></label></div>
                                <p class="muted">"The checkout must contain taskitty.json pointing to the selected workspace. Cline provider credentials stay in Cline. The schedule runs while the local API server is running."</p>
                                <div class="settings-worker-actions"><button class="btn primary" type="button" disabled=move || worker_busy.get() || !status.get().running on:click=move |_| { worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_save(worker_config.get_untracked()).await { Ok(snapshot) => { worker_config.set(snapshot.config); worker_status.set(snapshot.status); worker_message.set("Worker settings saved.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><Pin size=15 />"Save worker settings"</button><button class="btn" type="button" disabled=move || worker_busy.get() || !status.get().running on:click=move |_| { worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_get().await { Ok(snapshot) => { worker_config.set(snapshot.config); worker_status.set(snapshot.status); worker_message.set("Status refreshed.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><Network size=15 />"Refresh status"</button></div>
                                <div class="settings-worker-actions"><input class="text" type="number" min="1" placeholder="Task ID for a specific run" prop:value=move || worker_task_id.get() on:input=move |ev| worker_task_id.set(event_target_value(&ev)) /><button class="btn" type="button" disabled=move || worker_busy.get() || !status.get().running || worker_status.get().running on:click=move |_| { let id = worker_task_id.get_untracked().parse::<i64>().ok(); if id.is_none() { worker_message.set("Enter a valid task ID.".into()); return; } worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_run(id, worker_config.get_untracked().workspace, None).await { Ok(s) => { worker_status.set(s); worker_message.set("Cline started for the selected task.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><GitBranch size=15 />"Run task"</button><button class="btn" type="button" disabled=move || worker_busy.get() || !status.get().running || worker_status.get().running on:click=move |_| { worker_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::automation_worker_run(None, worker_config.get_untracked().workspace, None).await { Ok(s) => { worker_status.set(s); worker_message.set("Cline started for the next eligible task.".into()); }, Err(e) => worker_message.set(e), } worker_busy.set(false); }); }><GitBranch size=15 />"Run next"</button></div>
                                <p class="muted" role="status">{move || { let s = worker_status.get(); if s.running { format!("Working on task #{}", s.active_task_id.unwrap_or_default()) } else if let Some(e) = s.last_error { e } else { worker_message.get() } }}</p>
                            </section>
                            <section class="settings-section settings-server-card settings-integration-primary">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Network size=18 /></span><div><h3>"Local API server"</h3><p class="muted">{move || if status.get().url.is_empty() { "Loopback-only connection (status unavailable)".to_string() } else { format!("Loopback-only connection at {}", status.get().url) }}</p></div></div><div class=move || if !server_error.get().is_empty() { "api-status error" } else if status.get().running { "api-status on" } else { "api-status off" } role="status"><span class=move || if !server_error.get().is_empty() { "api-dot err" } else if status.get().running { "api-dot on" } else { "api-dot off" } aria-hidden="true"></span><strong>{move || if !server_error.get().is_empty() { "Error".to_string() } else if status.get().running { "Running".to_string() } else { "Stopped".to_string() }}</strong></div></header>
                                <div class="settings-server-detail"><div><span>"STATUS"</span><strong class=move || if server_error.get().is_empty() { "" } else { "error" }>{move || if !server_error.get().is_empty() { server_error.get() } else { match (status.get().running, status.get().pid) { (true, Some(pid)) => format!("Running · PID {pid}"), (true, None) => "Running".to_string(), _ => "Not running".to_string() } }}</strong></div><button class="btn api-toggle" type="button" disabled=move || busy.get() on:click=move |_| if status.get().running { stop_action() } else { start_action() }>{move || if busy.get() { "Working…" } else if status.get().running { "Stop server" } else { "Start server" }}</button></div>
                            </section>

                            <section class="settings-section settings-token-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><Pin size=18 /></span><div><h3>"Access token"</h3><p class="muted">"Stored locally. Keep this credential private."</p></div></div><span class="settings-private">"Private"</span></header>
                                <div class="token-row">
                                    <input class="text api-token" type=move || if token_visible.get() { "text" } else { "password" } readonly prop:value=move || token.get() aria-label="API token" />
                                    <button class="btn" type="button" on:click=move |_| token_visible.update(|shown| *shown = !*shown)>{move || if token_visible.get() { "Hide" } else { "Show" }}</button>
                                    <button class="btn primary" type="button" title="Copy token to clipboard" on:click=copy_action>{"Copy"}</button>
                                </div>
                            </section>

                            <section class="settings-section settings-server-card settings-companion-card settings-companion-icon-card">
                                <span class="settings-card-icon settings-card-floating-icon"><GitBranch size=18 /></span>
                                <header><div><h3>"Android companion"</h3><p class="muted">{move || if companion.get().enabled { if companion.get().url.is_empty() { "Enabled — start the local server to open the listener".to_string() } else if companion.get().mode == "tls" { format!("Encrypted endpoint open at {} (phones must trust the self-signed certificate once)", companion.get().url) } else { format!("LAN endpoint open at {}", companion.get().url) } } else { "Opt-in pairing for the Android app. The desktop master token never works on this listener.".to_string() }}</p></div><div class=move || if companion.get().enabled { "api-status on" } else { "api-status off" } role="status"><span class=move || if companion.get().enabled { "api-dot on" } else { "api-dot off" } aria-hidden="true"></span><strong>{move || if companion.get().enabled { "Enabled".to_string() } else { "Disabled".to_string() }}</strong></div></header>
                                <div class="settings-server-detail"><div><span>"Endpoint URL"</span><strong>{move || if companion.get().url.is_empty() { "—".to_string() } else { companion.get().url.clone() }}</strong></div><div class="companion-mode" role="radiogroup" aria-label="Companion transport"><button type="button" role="radio" aria-checked=move || aria_state(companion_mode.get() == "lan") disabled=move || companion_busy.get() on:click=move |_| { if companion.get_untracked().enabled && companion.get_untracked().mode != "lan" { apply_companion_mode("lan"); } else { companion_mode.set("lan".to_string()); } }>"Plain LAN"</button><button type="button" role="radio" aria-checked=move || aria_state(companion_mode.get() == "tls") disabled=move || companion_busy.get() on:click=move |_| { if companion.get_untracked().enabled && companion.get_untracked().mode != "tls" { apply_companion_mode("tls"); } else { companion_mode.set("tls".to_string()); } }>"Encrypted TLS"</button></div><button class="btn api-toggle" type="button" disabled=move || companion_busy.get() on:click=move |_| { let next = !companion.get_untracked().enabled; let mode = companion_mode.get(); companion_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::companion_set_enabled(next, &mode).await { Ok(s) => { companion_mode.set(s.mode.clone()); companion.set(s); } Err(e) => set_status(m, format!("could not update the companion endpoint: {e}")), } companion_busy.set(false); }); }>{move || if companion_busy.get() { "Working…" } else if companion.get().enabled { "Disable endpoint" } else { "Enable endpoint" }}</button></div>
                                <div class="companion-pairing">
                                    {move || match companion.get().pairing_code.clone() {
                                        None => view! { <button class="btn" type="button" disabled=move || companion_busy.get() || !companion.get().enabled on:click=move |_| { companion_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::companion_pairing_start().await { Ok(s) => companion.set(s), Err(e) => set_status(m, format!("could not start pairing: {e}")), } companion_busy.set(false); }); }>{move || if companion_busy.get() { "Working…" } else { "Start pairing" }}</button> }.into_any(),
                                        Some(code) => view! { <div class="companion-pairing-active">
                                            <div class="companion-qr" inner_html=move || companion.get().qr_svg.clone().unwrap_or_default() />
                                            <div><span>"PAIRING CODE"</span><strong class="companion-code">{code}</strong><p class="muted">"Scan the QR or type the code in Taskitty on your phone. The code is single-use and never shown again."</p></div>
                                            {move || companion.get().tls_fingerprint.clone().map(|fingerprint| view! { <div><span>"TLS FINGERPRINT"</span><strong class="companion-code">{fingerprint}</strong><p class="muted">"Copy this value into Android to pin this desktop certificate."</p></div> })}
                                            <button class="btn" type="button" disabled=move || companion_busy.get() on:click=move |_| { companion_busy.set(true); leptos::task::spawn_local(async move { match crate::ipc::companion_pairing_cancel().await { Ok(s) => companion.set(s), Err(e) => set_status(m, format!("could not cancel pairing: {e}")), } companion_busy.set(false); }); }>"Cancel pairing"</button>
                                        </div> }.into_any(),
                                    }}
                                </div>
                                <div class="companion-devices-wrap">
                                    <span class="companion-label">"PAIRED DEVICES"</span>
                                    {move || if companion.get().devices.is_empty() {
                                        view! { <p class="muted">"No paired devices yet."</p> }.into_any()
                                    } else {
                                        view! { <ul class="companion-devices">{companion.get().devices.iter().map(|d| { let id = d.id.clone(); let name = d.name.clone(); let created_at = d.created_at.clone(); view! { <li><div><strong>{name}</strong><small>{format!("Paired {}", created_at)}</small></div><button class="btn" type="button" disabled=move || companion_busy.get() on:click=move |_| { companion_busy.set(true); let value = id.clone(); leptos::task::spawn_local(async move { match crate::ipc::companion_device_revoke(&value).await { Ok(s) => companion.set(s), Err(e) => set_status(m, format!("could not revoke the device: {e}")), } companion_busy.set(false); }); }>"Revoke"</button></li> } }).collect_view()}</ul> }.into_any()
                                    }}
                                </div>
                            </section>

                            <section class="settings-section settings-about-card">
                                <header><div class="settings-card-heading"><span class="settings-card-icon"><FileText size=18 /></span><div><h3>"Connection guide"</h3><p class="muted">"Use the local /v1 endpoints from scripts and development tools."</p></div></div></header>
                                <div class="api-info">
                                    <p>{"The server only binds to 127.0.0.1 and never leaves this machine. Every write requires the token above."}</p>
                                    <code class="api-info-cmd">{move || format!("curl -H \"Authorization: Bearer <token>\" {}/v1/health", status.get().url)}</code>
                                    <p>{"Server state and logs live in Taskitty's local data folder. The service may continue running after this window closes."}</p>
                                </div>
                            </section>
                        </div>
                    </div>
                    <footer class="settings-footer"><span>"Changes save automatically"</span><button class="btn primary" type="button" on:click=close>"Done"</button></footer>
                </div>
            </section>
        </div>
    }
}
