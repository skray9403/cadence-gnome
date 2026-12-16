use crate::audio::CadenceAudioEngine;
use crate::state::AppController;
use cadence_core::AppThemeMode;
use gtk4::prelude::*;
use gtk4 as gtk;
use libadwaita as adw;
use libadwaita::prelude::*;

pub fn apply_theme_mode(mode: AppThemeMode, window: &adw::ApplicationWindow) {
    let style = adw::StyleManager::default();
    window.remove_css_class("cadence-amoled");
    match mode {
        AppThemeMode::System => style.set_color_scheme(adw::ColorScheme::Default),
        AppThemeMode::Light => style.set_color_scheme(adw::ColorScheme::ForceLight),
        AppThemeMode::Dark => style.set_color_scheme(adw::ColorScheme::ForceDark),
        AppThemeMode::Amoled => {
            style.set_color_scheme(adw::ColorScheme::ForceDark);
            window.add_css_class("cadence-amoled");
        }
    }
}

pub fn show_preferences_dialog(
    window: &adw::ApplicationWindow,
    controller: AppController,
    audio: Option<CadenceAudioEngine>,
    toast_overlay: adw::ToastOverlay,
) {
    let dialog = adw::PreferencesDialog::builder()
        .title("Settings")
        .build();

    let prefs = controller.prefs_repo.load();

    // Page 1: General & Appearance
    let general_page = adw::PreferencesPage::builder()
        .title("General")
        .icon_name("preferences-system-symbolic")
        .build();

    let appearance = adw::PreferencesGroup::builder().title("Appearance").build();
    let theme_model = gtk::StringList::new(&["System", "Light", "Dark", "AMOLED"]);
    let theme_row = adw::ComboRow::builder()
        .title("Theme")
        .subtitle("Follows GNOME color scheme or forces Light, Dark, or true-black AMOLED")
        .model(&theme_model)
        .selected(match prefs.theme_mode {
            AppThemeMode::System => 0,
            AppThemeMode::Light => 1,
            AppThemeMode::Dark => 2,
            AppThemeMode::Amoled => 3,
        })
        .build();
    {
        let ctrl = controller.clone();
        let win = window.clone();
        theme_row.connect_selected_notify(move |r| {
            let mode = match r.selected() {
                1 => AppThemeMode::Light,
                2 => AppThemeMode::Dark,
                3 => AppThemeMode::Amoled,
                _ => AppThemeMode::System,
            };
            ctrl.set_theme_mode(mode);
            apply_theme_mode(mode, &win);
        });
    }
    appearance.add(&theme_row);

    let artwork_row = adw::SwitchRow::builder()
        .title("High-res Apple Music artwork")
        .subtitle("Match tracks with 1200×1200 Apple Music artwork and clean metadata")
        .active(prefs.apple_music_cross_match)
        .build();
    {
        let ctrl = controller.clone();
        artwork_row.connect_active_notify(move |r| {
            let v = r.is_active();
            let _ = ctrl.update_preferences(|p| p.apple_music_cross_match = v);
        });
    }
    appearance.add(&artwork_row);
    general_page.add(&appearance);

    // Playback & Smart Cache
    let playback = adw::PreferencesGroup::builder()
        .title("Playback & Smart Cache")
        .build();

    let usb_row = adw::SwitchRow::builder()
        .title("USB DAC / PipeWire Direct Output")
        .subtitle("Auto-bypass DSP when bit-perfect USB DAC hardware is active")
        .active(prefs.usb_direct_audio)
        .build();
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        usb_row.connect_active_notify(move |r| {
            let v = r.is_active();
            let _ = ctrl.update_preferences(|p| p.usb_direct_audio = v);
            if let Some(a) = &eng {
                a.set_usb_bit_perfect(v);
            }
        });
    }
    playback.add(&usb_row);

    let gapless_row = adw::SwitchRow::builder()
        .title("Gapless playback")
        .active(prefs.gapless_playback)
        .build();
    {
        let ctrl = controller.clone();
        gapless_row.connect_active_notify(move |r| {
            let v = r.is_active();
            let _ = ctrl.update_preferences(|p| p.gapless_playback = v);
        });
    }
    playback.add(&gapless_row);

    let autoplay_row = adw::SwitchRow::builder()
        .title("Autoplay infinity")
        .subtitle("Automatically queue YouTube Music radio tracks when the queue ends")
        .active(prefs.autoplay_infinity)
        .build();
    {
        let ctrl = controller.clone();
        autoplay_row.connect_active_notify(move |r| {
            let v = r.is_active();
            let _ = ctrl.update_preferences(|p| p.autoplay_infinity = v);
        });
    }
    playback.add(&autoplay_row);

    let studio_guard_row = adw::SwitchRow::builder()
        .title("Clean Studio Guard")
        .subtitle("Filter out slowed/reverb, lyric videos, reactions, and 1-hour mixes")
        .active(prefs.clean_studio_guard)
        .build();
    {
        let ctrl = controller.clone();
        studio_guard_row.connect_active_notify(move |r| {
            let v = r.is_active();
            let _ = ctrl.update_preferences(|p| p.clean_studio_guard = v);
        });
    }
    playback.add(&studio_guard_row);

    let crossfade_row = adw::SpinRow::with_range(0.0, 12.0, 1.0);
    crossfade_row.set_title("Crossfade (seconds)");
    crossfade_row.set_value(prefs.crossfade_seconds as f64);
    {
        let ctrl = controller.clone();
        crossfade_row.connect_value_notify(move |r| {
            let v = r.value() as u32;
            let _ = ctrl.update_preferences(|p| p.crossfade_seconds = v);
        });
    }
    playback.add(&crossfade_row);

    let cache_row = adw::SpinRow::with_range(0.0, 10.0, 1.0);
    cache_row.set_title("Smart Cache cap (GB)");
    cache_row.set_value(prefs.smart_cache_cap_gb as f64);
    {
        let ctrl = controller.clone();
        cache_row.connect_value_notify(move |r| {
            let v = r.value() as u32;
            let _ = ctrl.update_preferences(|p| p.smart_cache_cap_gb = v);
        });
    }
    playback.add(&cache_row);
    general_page.add(&playback);

    // Page 2: Accounts & Import
    let accounts_page = adw::PreferencesPage::builder()
        .title("Accounts & Import")
        .icon_name("system-users-symbolic")
        .build();

    // YouTube Music Account
    let yt_group = adw::PreferencesGroup::builder()
        .title("YouTube Music")
        .description("Paste a signed-in Cookie header from music.youtube.com for personal Quick picks")
        .build();

    let yt_cookie_row = adw::PasswordEntryRow::builder()
        .title("Cookie (SAPISID)")
        .show_apply_button(true)
        .build();
    yt_cookie_row.set_text(&prefs.yt_cookie);
    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        yt_cookie_row.connect_apply(move |r| {
            let c = r.text().to_string();
            let _ = ctrl.update_preferences(|p| p.yt_cookie = c);
            toasts.add_toast(adw::Toast::new("YouTube Music cookie saved"));
        });
    }
    yt_group.add(&yt_cookie_row);
    accounts_page.add(&yt_group);

    // Apple Music Personal Account Sync
    let apple_group = adw::PreferencesGroup::builder()
        .title("Apple Music")
        .description("Sign in at music.apple.com and paste your media-user-token cookie to sync personal playlists")
        .build();

    let apple_token_row = adw::PasswordEntryRow::builder()
        .title("Media-User-Token")
        .show_apply_button(true)
        .build();
    apple_token_row.set_text(&prefs.apple_music_token);
    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        apple_token_row.connect_apply(move |r| {
            let tok = r.text().to_string();
            let _ = ctrl.update_preferences(|p| p.apple_music_token = tok);
            toasts.add_toast(adw::Toast::new("Apple Music token saved"));
        });
    }
    apple_group.add(&apple_token_row);

    let apple_sync_row = adw::ActionRow::builder()
        .title("Sync Apple Music Playlists")
        .subtitle("Fetches your personal library playlists into the Library tab")
        .build();
    let apple_open_btn = gtk::Button::with_label("Open Web");
    apple_open_btn.set_valign(gtk::Align::Center);
    {
        let win = window.clone();
        apple_open_btn.connect_clicked(move |_| {
            let launcher = gtk::UriLauncher::new("https://music.apple.com");
            launcher.launch(Some(&win), gtk::gio::Cancellable::NONE, |_| {});
        });
    }
    let apple_sync_btn = gtk::Button::with_label("Sync");
    apple_sync_btn.add_css_class("suggested-action");
    apple_sync_btn.set_valign(gtk::Align::Center);
    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        let btn_c = apple_sync_btn.clone();
        apple_sync_btn.connect_clicked(move |_| {
            btn_c.set_sensitive(false);
            let (tx, rx) = std::sync::mpsc::channel::<Result<usize, String>>();
            let ctrl_bg = ctrl.clone();
            ctrl.runtime.spawn(async move {
                let _ = tx.send(ctrl_bg.sync_apple_music_library().await);
            });
            let toasts_c = toasts.clone();
            let btn_done = btn_c.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                match rx.try_recv() {
                    Ok(Ok(n)) => {
                        btn_done.set_sensitive(true);
                        toasts_c.add_toast(adw::Toast::new(&format!("Synced {n} Apple Music playlists")));
                        glib::ControlFlow::Break
                    }
                    Ok(Err(err)) => {
                        btn_done.set_sensitive(true);
                        toasts_c.add_toast(adw::Toast::new(&err));
                        glib::ControlFlow::Break
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(_) => glib::ControlFlow::Break,
                }
            });
        });
    }
    apple_sync_row.add_suffix(&apple_open_btn);
    apple_sync_row.add_suffix(&apple_sync_btn);
    apple_group.add(&apple_sync_row);
    accounts_page.add(&apple_group);

    // Spotify Personal Account Sync
    let spotify_group = adw::PreferencesGroup::builder()
        .title("Spotify")
        .description("Sign in at open.spotify.com and paste your sp_dc cookie to sync personal playlists")
        .build();

    let spotify_cookie_row = adw::PasswordEntryRow::builder()
        .title("Spotify sp_dc Cookie")
        .show_apply_button(true)
        .build();
    spotify_cookie_row.set_text(&prefs.spotify_cookie);
    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        spotify_cookie_row.connect_apply(move |r| {
            let c = r.text().to_string();
            let _ = ctrl.update_preferences(|p| p.spotify_cookie = c);
            toasts.add_toast(adw::Toast::new("Spotify sp_dc cookie saved"));
        });
    }
    spotify_group.add(&spotify_cookie_row);

    let spotify_sync_row = adw::ActionRow::builder()
        .title("Sync Spotify Playlists")
        .subtitle("Fetches your Spotify playlists and resolves tracks on play")
        .build();
    let spotify_open_btn = gtk::Button::with_label("Open Web");
    spotify_open_btn.set_valign(gtk::Align::Center);
    {
        let win = window.clone();
        spotify_open_btn.connect_clicked(move |_| {
            let launcher = gtk::UriLauncher::new("https://open.spotify.com");
            launcher.launch(Some(&win), gtk::gio::Cancellable::NONE, |_| {});
        });
    }
    let spotify_sync_btn = gtk::Button::with_label("Sync");
    spotify_sync_btn.add_css_class("suggested-action");
    spotify_sync_btn.set_valign(gtk::Align::Center);
    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        let btn_c = spotify_sync_btn.clone();
        spotify_sync_btn.connect_clicked(move |_| {
            btn_c.set_sensitive(false);
            let (tx, rx) = std::sync::mpsc::channel::<Result<usize, String>>();
            let ctrl_bg = ctrl.clone();
            ctrl.runtime.spawn(async move {
                let _ = tx.send(ctrl_bg.sync_spotify_library().await);
            });
            let toasts_c = toasts.clone();
            let btn_done = btn_c.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                match rx.try_recv() {
                    Ok(Ok(n)) => {
                        btn_done.set_sensitive(true);
                        toasts_c.add_toast(adw::Toast::new(&format!("Synced {n} Spotify playlists")));
                        glib::ControlFlow::Break
                    }
                    Ok(Err(err)) => {
                        btn_done.set_sensitive(true);
                        toasts_c.add_toast(adw::Toast::new(&err));
                        glib::ControlFlow::Break
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(_) => glib::ControlFlow::Break,
                }
            });
        });
    }
    spotify_sync_row.add_suffix(&spotify_open_btn);
    spotify_sync_row.add_suffix(&spotify_sync_btn);
    spotify_group.add(&spotify_sync_row);
    accounts_page.add(&spotify_group);

    let import_group = adw::PreferencesGroup::builder()
        .title("Import Playlist by URL")
        .description("Supports YouTube Music, Apple Music, and Spotify public playlist URLs")
        .build();
    let import_row = adw::EntryRow::builder()
        .title("Playlist URL")
        .show_apply_button(true)
        .build();
    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        import_row.connect_apply(move |r| {
            let url = r.text().to_string();
            if url.trim().is_empty() {
                return;
            }
            let ctrl_c = ctrl.clone();
            let toasts_c = toasts.clone();
            let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
            ctrl.runtime.spawn(async move {
                let res = ctrl_c.import_playlist_url(&url).await;
                let _ = tx.send(res);
            });
            glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                match rx.try_recv() {
                    Ok(Ok(msg)) => {
                        toasts_c.add_toast(adw::Toast::new(&msg));
                        glib::ControlFlow::Break
                    }
                    Ok(Err(err)) => {
                        toasts_c.add_toast(adw::Toast::new(&err));
                        glib::ControlFlow::Break
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                    Err(_) => glib::ControlFlow::Break,
                }
            });
        });
    }
    import_group.add(&import_row);
    accounts_page.add(&import_group);

    dialog.add(&general_page);
    dialog.add(&accounts_page);
    dialog.present(Some(window));
}
