use crate::audio::CadenceAudioEngine;
use crate::mpris::{MprisCommand, MprisSnapshot, start_mpris_service};
use crate::state::AppController;
use crate::ui::albums_view::AlbumsView;
use crate::ui::library_view::LibraryView;
use crate::ui::now_playing::{AmberolPlayerCanvas, show_nectar_dialog};
use crate::ui::preferences_dialog::{apply_theme_mode, show_preferences_dialog};
use crate::ui::search_view::SearchView;
use cadence_core::Track;
use cadence_lyrics::LyricsRepository;
use cadence_nectar::NectarEvent;
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation, gdk};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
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
        .default_width(980)
        .default_height(660)
        .width_request(360)
        .height_request(480)
        .build();

    let prefs = controller.prefs_repo.load();
    apply_theme_mode(prefs.theme_mode, &window);

    let toast_overlay = adw::ToastOverlay::new();
    let split_view = adw::OverlaySplitView::builder()
        .show_sidebar(true)
        .min_sidebar_width(320.0)
        .max_sidebar_width(440.0)
        .sidebar_width_fraction(0.42)
        .build();

    let bp_cond = adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        780.0,
        adw::LengthUnit::Px,
    );
    let breakpoint = adw::Breakpoint::new(bp_cond);
    breakpoint.add_setter(&split_view, "collapsed", Some(&true.to_value()));
    window.add_breakpoint(breakpoint);

    let mpris_snapshot = Arc::new(RwLock::new(MprisSnapshot::default()));
    let (mpris_tx, mut mpris_rx) = mpsc::unbounded_channel::<MprisCommand>();
    {
        let snap = mpris_snapshot.clone();
        controller.runtime.spawn(async move {
            let _ = start_mpris_service(snap, mpris_tx).await;
        });
    }

    // Start NectarCast v2 (QUIC mTLS + mDNS) & legacy v1 TCP listener
    let (nectar_tx, mut nectar_rx) = mpsc::unbounded_channel::<NectarEvent>();
    {
        let nectar = controller.nectar.clone();
        let nectar_st = controller.nectar_state.clone();
        controller.runtime.spawn(async move {
            if let Ok(addr) = nectar.start_server(nectar_tx).await {
                let q_port = nectar.quic_port();
                if let Ok(mut st) = nectar_st.write() {
                    st.local_endpoint = format!("0.0.0.0:{}", addr.port());
                    if q_port > 0 {
                        st.v2_quic_endpoint = format!("0.0.0.0:{q_port}");
                        st.mdns_active = true;
                    }
                    st.v2_device_id = nectar.device_id.clone();
                }
            }
        });
    }

    // Sidebar stack (Queue / Library / Albums / Search / Lyrics)
    let sidebar_toolbar = adw::ToolbarView::new();
    sidebar_toolbar.add_css_class("amberol-sidebar");

    let sidebar_stack = adw::ViewStack::new();
    let sidebar_switcher = adw::ViewSwitcher::builder()
        .stack(&sidebar_stack)
        .policy(adw::ViewSwitcherPolicy::Narrow)
        .build();

    let sidebar_header = adw::HeaderBar::builder()
        .show_end_title_buttons(false)
        .show_start_title_buttons(false)
        .build();
    sidebar_header.set_title_widget(Some(&sidebar_switcher));
    sidebar_toolbar.add_top_bar(&sidebar_header);

    let queue_list = gtk::ListBox::new();
    queue_list.add_css_class("boxed-list");
    queue_list.set_selection_mode(gtk::SelectionMode::None);

    let lyr_list = gtk::Box::new(Orientation::Vertical, 10);

    let refresh_queue: Rc<dyn Fn(Rc<dyn Fn(Track)>)> = {
        let ctrl = controller.clone();
        let q_list = queue_list.clone();
        Rc::new(move |on_play: Rc<dyn Fn(Track)>| {
            while let Some(child) = q_list.first_child() {
                q_list.remove(&child);
            }
            let st = ctrl.ui_state.read().map(|s| s.clone()).unwrap_or_default();
            let upcoming = st.up_next_tracks();
            if upcoming.is_empty() {
                let empty = adw::ActionRow::builder()
                    .title("Queue is empty")
                    .subtitle("Play a track from Library or Search to build your queue.")
                    .build();
                q_list.append(&empty);
                return;
            }
            for t in upcoming.iter().take(40) {
                let row = adw::ActionRow::builder()
                    .title(&*glib::markup_escape_text(&t.title))
                    .subtitle(&*glib::markup_escape_text(&format!(
                        "{} · {}",
                        t.artist,
                        t.formatted_duration()
                    )))
                    .activatable(true)
                    .build();
                let play_cb = on_play.clone();
                let tc = t.clone();
                row.connect_activated(move |_| play_cb(tc.clone()));
                q_list.append(&row);
            }
        })
    };

    let refresh_lyrics: Rc<dyn Fn()> = {
        let ctrl = controller.clone();
        let l_box = lyr_list.clone();
        Rc::new(move || {
            while let Some(child) = l_box.first_child() {
                l_box.remove(&child);
            }
            let pos_ms = ctrl.ui_state.read().map(|s| s.position_ms).unwrap_or(0);
            if let Ok(Some(doc)) = ctrl.lyrics_doc.read().map(|d| d.clone()) {
                let active_idx = doc.active_line_index(pos_ms);
                for (i, line) in doc.lines.iter().enumerate() {
                    let lbl = gtk::Label::new(Some(&line.text));
                    lbl.set_wrap(true);
                    lbl.set_halign(gtk::Align::Start);
                    if Some(i) == active_idx {
                        lbl.add_css_class("title-3");
                    } else {
                        lbl.add_css_class("dim-label");
                    }
                    l_box.append(&lbl);
                }
            } else {
                let empty = gtk::Label::new(Some(
                    "Lyrics load automatically from Local LRC, NetEase, LRCLIB, and YouTube Music.",
                ));
                empty.add_css_class("dim-label");
                empty.set_wrap(true);
                empty.set_halign(gtk::Align::Start);
                l_box.append(&empty);
            }
        })
    };

    let play_track_slot: Rc<RefCell<Option<Rc<dyn Fn(Track)>>>> = Rc::new(RefCell::new(None));

    let play_track_fn: Rc<dyn Fn(Track)> = {
        let ctrl = controller.clone();
        let eng = audio.clone();
        let toasts = toast_overlay.clone();
        let snap = mpris_snapshot.clone();
        let rq = refresh_queue.clone();
        let rl = refresh_lyrics.clone();
        let slot = play_track_slot.clone();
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
            if let Some(cb) = slot.borrow().as_ref() {
                rq(cb.clone());
            }

            let ctrl_c = ctrl.clone();
            let eng_c = eng.clone();
            let toasts_c = toasts.clone();
            let track_c = track.clone();
            let rl_c = rl.clone();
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
                        rl_c();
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
    *play_track_slot.borrow_mut() = Some(play_track_fn.clone());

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

    // Build Queue sidebar page
    let queue_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();
    let queue_clamp = adw::Clamp::builder()
        .maximum_size(520)
        .margin_top(12)
        .margin_bottom(20)
        .margin_start(12)
        .margin_end(12)
        .build();
    queue_clamp.set_child(Some(&queue_list));
    queue_scroller.set_child(Some(&queue_clamp));
    refresh_queue(play_track_fn.clone());

    // Build Library, Albums, Search sidebar pages
    let library_view = LibraryView::new(controller.clone(), toast_overlay.clone(), play_track_fn.clone());
    let albums_view = AlbumsView::new(controller.clone(), play_track_fn.clone());
    let search_view = SearchView::new(controller.clone(), toast_overlay.clone(), play_track_fn.clone());

    // Build Lyrics sidebar page
    let lyrics_page = gtk::Box::new(Orientation::Vertical, 10);
    lyrics_page.set_margin_top(12);
    lyrics_page.set_margin_bottom(16);
    lyrics_page.set_margin_start(14);
    lyrics_page.set_margin_end(14);

    let lyr_tools = gtk::Box::new(Orientation::Horizontal, 8);
    let export_btn = gtk::Button::with_label("Export .lrc");
    export_btn.add_css_class("pill");
    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        export_btn.connect_clicked(move |_| {
            let track = ctrl.ui_state.read().ok().and_then(|s| s.current_track.clone());
            let doc = ctrl.lyrics_doc.read().ok().and_then(|d| d.clone());
            if let (Some(t), Some(d)) = (track, doc) {
                match LyricsRepository::export_lrc_to_music_folder(&t, &d) {
                    Ok(path) => toasts.add_toast(adw::Toast::new(&format!(
                        "Exported LRC to {}",
                        path.display()
                    ))),
                    Err(e) => toasts.add_toast(adw::Toast::new(&e.to_string())),
                }
            } else {
                toasts.add_toast(adw::Toast::new("No lyrics loaded to export"));
            }
        });
    }
    lyr_tools.append(&export_btn);
    lyrics_page.append(&lyr_tools);
    let lyr_scroller = gtk::ScrolledWindow::builder().vexpand(true).build();
    lyr_scroller.set_child(Some(&lyr_list));
    lyrics_page.append(&lyr_scroller);
    refresh_lyrics();

    sidebar_stack.add_titled_with_icon(
        &queue_scroller,
        Some("queue"),
        "Queue",
        "view-list-symbolic",
    );
    sidebar_stack.add_titled_with_icon(
        &library_view.root,
        Some("library"),
        "Library",
        "library-music-symbolic",
    );
    sidebar_stack.add_titled_with_icon(
        &albums_view.root,
        Some("albums"),
        "Albums",
        "media-optical-symbolic",
    );
    sidebar_stack.add_titled_with_icon(
        &search_view.root,
        Some("search"),
        "Search",
        "system-search-symbolic",
    );
    sidebar_stack.add_titled_with_icon(
        &lyrics_page,
        Some("lyrics"),
        "Lyrics",
        "format-justify-left-symbolic",
    );

    sidebar_toolbar.set_content(Some(&sidebar_stack));
    split_view.set_sidebar(Some(&sidebar_toolbar));

    // Main Amberol Player Canvas + HeaderBar
    let content_toolbar = adw::ToolbarView::new();
    let content_header = adw::HeaderBar::new();
    content_header.set_title_widget(Some(&adw::WindowTitle::new("Cadence Music", "")));

    let sidebar_toggle = gtk::ToggleButton::new();
    sidebar_toggle.set_icon_name("dock-left-symbolic");
    sidebar_toggle.set_active(true);
    sidebar_toggle.set_tooltip_text(Some("Toggle Playlist & Library"));
    split_view
        .bind_property("show-sidebar", &sidebar_toggle, "active")
        .bidirectional()
        .sync_create()
        .build();

    let search_shortcut_btn = gtk::Button::from_icon_name("system-search-symbolic");
    search_shortcut_btn.set_tooltip_text(Some("Search Music"));
    {
        let sv = split_view.clone();
        let st = sidebar_stack.clone();
        let entry = search_view.entry.clone();
        search_shortcut_btn.connect_clicked(move |_| {
            sv.set_show_sidebar(true);
            st.set_visible_child_name("search");
            entry.grab_focus();
        });
    }

    content_header.pack_start(&sidebar_toggle);
    content_header.pack_start(&search_shortcut_btn);

    let nectar_hdr_btn = gtk::Button::from_icon_name("network-wireless-symbolic");
    nectar_hdr_btn.set_tooltip_text(Some("NectarCast v2 Continuity"));
    {
        let win = window.clone();
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        nectar_hdr_btn.connect_clicked(move |_| {
            show_nectar_dialog(&win, ctrl.clone(), toasts.clone());
        });
    }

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
    content_header.pack_end(&settings_btn);
    content_header.pack_end(&nectar_hdr_btn);
    content_toolbar.add_top_bar(&content_header);

    let on_open_lyrics: Rc<dyn Fn()> = {
        let sv = split_view.clone();
        let st = sidebar_stack.clone();
        let rl = refresh_lyrics.clone();
        Rc::new(move || {
            rl();
            sv.set_show_sidebar(true);
            st.set_visible_child_name("lyrics");
        })
    };

    let player_canvas = AmberolPlayerCanvas::new(
        window.clone(),
        controller.clone(),
        audio.clone(),
        toast_overlay.clone(),
        on_prev.clone(),
        on_play_pause.clone(),
        on_next.clone(),
        on_open_lyrics,
    );

    content_toolbar.set_content(Some(&player_canvas.root));
    split_view.set_content(Some(&content_toolbar));

    toast_overlay.set_child(Some(&split_view));
    window.set_content(Some(&toast_overlay));

    // Periodic 250ms UI tick: sync playback progress, MPRIS2 commands, and NectarCast v2 events
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        let canvas = player_canvas.clone();
        let snap = mpris_snapshot.clone();
        let pp = on_play_pause.clone();
        let next = on_next.clone();
        let prev = on_prev.clone();
        let play_cb = play_track_fn.clone();
        let toasts = toast_overlay.clone();
        let rq = refresh_queue.clone();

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

            let peer_count = ctrl.nectar.peers().len();
            if let Ok(st) = ctrl.ui_state.read() {
                canvas.update(&st, peer_count);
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
                            "NectarCast handoff from {}",
                            h.controller_name
                        )));
                        if let Ok(mut st) = ctrl.ui_state.write() {
                            st.yt_queue = h.queue.clone();
                        }
                        rq(play_cb.clone());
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
                    NectarEvent::PeersUpdated => {
                        if let Ok(mut st) = ctrl.nectar_state.write() {
                            st.peers = ctrl.nectar.peers();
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
