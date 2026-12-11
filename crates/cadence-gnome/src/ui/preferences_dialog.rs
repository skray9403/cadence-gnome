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

    let yt_group = adw::PreferencesGroup::builder()
        .title("YouTube Music & Apple Music")
        .description("Paste a signed-in Cookie header from music.youtube.com or an Apple Media-User-Token")
        .build();

    let yt_cookie_row = adw::PasswordEntryRow::builder()
        .title("YouTube Music Cookie (SAPISID)")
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

    let apple_token_row = adw::PasswordEntryRow::builder()
        .title("Apple Music Media-User-Token (BYO)")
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
    yt_group.add(&apple_token_row);
    accounts_page.add(&yt_group);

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
