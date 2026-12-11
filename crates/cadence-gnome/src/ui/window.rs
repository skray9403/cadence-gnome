use crate::audio::CadenceAudioEngine;
use crate::mpris::{MprisCommand, MprisSnapshot, start_mpris_service};
use crate::state::AppController;
use crate::ui::albums_view::AlbumsView;
use crate::ui::library_view::LibraryView;
use crate::ui::mini_player::MiniPlayerBar;
use crate::ui::now_playing::show_now_playing_dialog;
use crate::ui::preferences_dialog::{apply_theme_mode, show_preferences_dialog};
use crate::ui::search_view::SearchView;
use cadence_core::Track;
use cadence_nectar::NectarEvent;
use gtk4::prelude::*;
use gtk4::{self as gtk, gdk};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;

pub fn build_ui(app: &adw::Application) {
    load_css();

    let controller = AppController::new();
    let initial_dsp = controller.dsp_config.read().map(|c| c.clone()).unwrap_or_default();
    let audio = CadenceAudioEngine::new(initial_dsp).ok();

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Cadence Music")
        .default_width(1040)
        .default_height(720)
        .build();

    let prefs = controller.prefs_repo.load();
    apply_theme_mode(prefs.theme_mode, &window);

    let toast_overlay = adw::ToastOverlay::new();
    let toolbar_view = adw::ToolbarView::new();

    let stack = adw::ViewStack::new();
    let switcher = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();

    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&switcher));

    let settings_btn = gtk::Button::from_icon_name("preferences-system-symbolic");
    settings_btn.set_tooltip_text(Some("Settings (Ctrl+,)"));
    {
        let win = window.clone();
        let ctrl = controller.clone();
        let eng = audio.clone();
        let toasts = toast_overlay.clone();
        settings_btn.connect_clicked(move |_| {
            show_preferences_dialog(&win, ctrl.clone(), eng.clone(), toasts.clone());
        });
    }
    header.pack_end(&settings_btn);
    toolbar_view.add_top_bar(&header);

    let mpris_snapshot = Arc::new(RwLock::new(MprisSnapshot::default()));
    let (mpris_tx, mut mpris_rx) = mpsc::unbounded_channel::<MprisCommand>();
    {
        let snap = mpris_snapshot.clone();
        controller.runtime.spawn(async move {
            let _ = start_mpris_service(snap, mpris_tx).await;
        });
    }

    // Start NectarLink LAN TCP server
    let (nectar_tx, mut nectar_rx) = mpsc::unbounded_channel::<NectarEvent>();
    {
        let nectar = controller.nectar.clone();
        let nectar_st = controller.nectar_state.clone();
        controller.runtime.spawn(async move {
            if let Ok(addr) = nectar.start_server(nectar_tx).await {
                if let Ok(mut st) = nectar_st.write() {
                    st.local_endpoint = format!("0.0.0.0:{}", addr.port());
                }
            }
        });
    }

    let play_track_fn: Rc<dyn Fn(Track)> = {
        let ctrl = controller.clone();
        let eng = audio.clone();
        let toasts = toast_overlay.clone();
        let snap = mpris_snapshot.clone();
        Rc::new(move |track: Track| {
            let stats = ctrl.extras.record_play(&track);
            if let Ok(mut st) = ctrl.ui_state.write() {
                st.current_track = Some(track.clone());
                st.is_playing = true;
                st.listening_stats = stats;
            }
            if let Ok(mut ms) = snap.write() {
                ms.track = Some(track.clone());
                ms.is_playing = true;
            }

            let ctrl_c = ctrl.clone();
            let eng_c = eng.clone();
            let toasts_c = toasts.clone();
            let track_c = track.clone();
            let (tx, rx) = std::sync::mpsc::channel::<Result<(String, String), String>>();
            ctrl.runtime.spawn(async move {
                let res = ctrl_c.resolve_playback_uri(&track_c).await;
                let _ = ctrl_c.resolve_and_store_lyrics(&track_c).await;
                let _ = tx.send(res);
            });
            let ui_state_c = ctrl.ui_state.clone();
            glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                match rx.try_recv() {
                    Ok(Ok((uri, codec))) => {
                        if let Some(a) = &eng_c {
                            a.play_uri(&uri);
                        }
                        if let Ok(mut st) = ui_state_c.write() {
                            if let Some(ref mut cur) = st.current_track {
                                cur.codec_label = codec;
                            }
                        }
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
        })
    };

    let on_play_pause: Rc<dyn Fn()> = {
        let ctrl = controller.clone();
        let eng = audio.clone();
        let snap = mpris_snapshot.clone();
        Rc::new(move || {
            let next_playing = if let Some(a) = &eng {
                let target = !a.is_playing();
                a.set_playing(target);
                target
            } else {
                false
            };
            if let Ok(mut st) = ctrl.ui_state.write() {
                st.is_playing = next_playing;
            }
            if let Ok(mut ms) = snap.write() {
                ms.is_playing = next_playing;
            }
        })
    };

    let on_next: Rc<dyn Fn()> = {
        let ctrl = controller.clone();
        let play_cb = play_track_fn.clone();
        Rc::new(move || {
            let next = ctrl
                .ui_state
                .read()
                .ok()
                .and_then(|s| s.up_next_tracks().into_iter().next());
            if let Some(t) = next {
                play_cb(t);
            }
        })
    };

    let on_prev: Rc<dyn Fn()> = {
        let eng = audio.clone();
        Rc::new(move || {
            if let Some(a) = &eng {
                a.seek_ms(0);
            }
        })
    };

    let library_view = LibraryView::new(controller.clone(), toast_overlay.clone(), play_track_fn.clone());
    let albums_view = AlbumsView::new(controller.clone(), play_track_fn.clone());
    let search_view = SearchView::new(controller.clone(), toast_overlay.clone(), play_track_fn.clone());

    stack.add_titled_with_icon(
        &library_view.root,
        Some("library"),
        "Library",
        "library-music-symbolic",
    );
    stack.add_titled_with_icon(
        &albums_view.root,
        Some("albums"),
        "Albums",
        "media-optical-symbolic",
    );
    stack.add_titled_with_icon(
        &search_view.root,
        Some("search"),
        "Search",
        "system-search-symbolic",
    );

    let mini_player = MiniPlayerBar::new(
        {
            let win = window.clone();
            let ctrl = controller.clone();
            let eng = audio.clone();
            let toasts = toast_overlay.clone();
            let play_cb = play_track_fn.clone();
            let prev_cb = on_prev.clone();
            let pp_cb = on_play_pause.clone();
            let next_cb = on_next.clone();
            move || {
                show_now_playing_dialog(
                    &win,
                    ctrl.clone(),
                    eng.clone(),
                    toasts.clone(),
                    play_cb.clone(),
                    prev_cb.clone(),
                    pp_cb.clone(),
                    next_cb.clone(),
                );
            }
        },
        {
            let f = on_prev.clone();
            move || f()
        },
        {
            let f = on_play_pause.clone();
            move || f()
        },
        {
            let f = on_next.clone();
            move || f()
        },
    );

    toolbar_view.set_content(Some(&stack));
    toolbar_view.add_bottom_bar(&mini_player.root);
    toast_overlay.set_child(Some(&toolbar_view));
    window.set_content(Some(&toast_overlay));

    // Periodic 250ms UI tick: sync playback progress, MPRIS2 commands, and NectarLink handoffs
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        let mini = mini_player.clone();
        let snap = mpris_snapshot.clone();
        let pp = on_play_pause.clone();
        let next = on_next.clone();
        let prev = on_prev.clone();
        let play_cb = play_track_fn.clone();
        let toasts = toast_overlay.clone();

        glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
            if let Some(a) = &eng {
                let (pos, dur) = a.position_and_duration_ms();
                let playing = a.is_playing();
                if let Ok(mut st) = ctrl.ui_state.write() {
                    st.position_ms = pos;
                    if dur > 0 {
                        st.duration_ms = dur;
                    }
                    st.is_playing = playing;
                }
                if let Ok(mut ms) = snap.write() {
                    ms.position_us = (pos * 1000) as i64;
                    ms.is_playing = playing;
                }
            }
            if let Ok(st) = ctrl.ui_state.read() {
                mini.update(st.current_track.as_ref(), st.is_playing, st.progress() as f64);
            }

            while let Ok(cmd) = mpris_rx.try_recv() {
                match cmd {
                    MprisCommand::PlayPause => pp(),
                    MprisCommand::Play => {
                        if let Some(a) = &eng {
                            a.set_playing(true);
                        }
                    }
                    MprisCommand::Pause | MprisCommand::Stop => {
                        if let Some(a) = &eng {
                            a.set_playing(false);
                        }
                    }
                    MprisCommand::Next => next(),
                    MprisCommand::Previous => prev(),
                    MprisCommand::SeekOffsetUs(off) => {
                        if let Some(a) = &eng {
                            let (pos, _) = a.position_and_duration_ms();
                            let target = (pos as i64 + off / 1000).max(0) as u64;
                            a.seek_ms(target);
                        }
                    }
                }
            }

            while let Ok(ev) = nectar_rx.try_recv() {
                match ev {
                    NectarEvent::Handoff(h) => {
                        toasts.add_toast(adw::Toast::new(&format!(
                            "NectarLink handoff from {}",
                            h.controller_name
                        )));
                        if let Ok(mut st) = ctrl.ui_state.write() {
                            st.yt_queue = h.queue.clone();
                        }
                        if let Some(first) = h
                            .queue
                            .iter()
                            .find(|t| t.yt_video_id.as_deref() == Some(h.active_video_id.as_str()))
                            .or_else(|| h.queue.first())
                            .cloned()
                        {
                            play_cb(first);
                        }
                    }
                    NectarEvent::Command { action, position_ms } => match action.as_str() {
                        "pause" => {
                            if let Some(a) = &eng {
                                a.set_playing(false);
                            }
                        }
                        "play" | "resume" => {
                            if let Some(a) = &eng {
                                a.set_playing(true);
                            }
                        }
                        "next" => next(),
                        "previous" => prev(),
                        "seek" => {
                            if let (Some(a), Some(pos)) = (&eng, position_ms) {
                                a.seek_ms(pos);
                            }
                        }
                        _ => {}
                    },
                    NectarEvent::Released => {
                        if let Some(a) = &eng {
                            a.set_playing(false);
                        }
                    }
                }
            }

            glib::ControlFlow::Continue
        });
    }

    // Initial background local library scan
    controller.scan_local_library();
    library_view.refresh();
    albums_view.refresh();

    window.present();
}

fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("../../../../data/style.css"));
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}
