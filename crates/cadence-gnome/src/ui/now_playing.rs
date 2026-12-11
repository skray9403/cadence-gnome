use crate::audio::CadenceAudioEngine;
use crate::state::AppController;
use crate::ui::dsp_panel::build_dsp_panel;
use crate::ui::nectar_sheet::build_nectar_panel;
use cadence_core::Track;
use cadence_lyrics::LyricsRepository;
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

/// Presents Cadence's full Now Playing sheet with integrated Playing Next, Synced Lyrics,
/// Audio Effects (DSP), and NectarLink tabs — matching Android Cadence's in-sheet UX.
pub fn show_now_playing_dialog(
    window: &adw::ApplicationWindow,
    controller: AppController,
    audio: Option<CadenceAudioEngine>,
    toast_overlay: adw::ToastOverlay,
    on_play_track: Rc<dyn Fn(Track)>,
    on_prev: Rc<dyn Fn()>,
    on_play_pause: Rc<dyn Fn()>,
    on_next: Rc<dyn Fn()>,
) {
    let dialog = adw::Dialog::builder()
        .title("Now Playing")
        .content_width(760)
        .content_height(640)
        .build();

    let toolbar = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    let stack = adw::ViewStack::new();
    let switcher = adw::ViewSwitcher::builder()
        .stack(&stack)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();
    header.set_title_widget(Some(&switcher));
    toolbar.add_top_bar(&header);

    // Tab 1: Player (Artwork, Scrubber, Transport)
    let player_box = gtk::Box::new(Orientation::Vertical, 16);
    player_box.set_margin_top(24);
    player_box.set_margin_bottom(24);
    player_box.set_margin_start(32);
    player_box.set_margin_end(32);
    player_box.set_valign(gtk::Align::Center);

    let state = controller.ui_state.read().map(|s| s.clone()).unwrap_or_default();
    let cur = state.current_track.clone();

    let cover = gtk::Image::from_icon_name("audio-x-generic-symbolic");
    cover.set_pixel_size(196);
    cover.add_css_class("cadence-hero-art");
    player_box.append(&cover);

    let title_lbl = gtk::Label::new(Some(
        cur.as_ref().map(|t| t.title.as_str()).unwrap_or("Nothing Playing"),
    ));
    title_lbl.add_css_class("title-1");
    let artist_lbl = gtk::Label::new(Some(
        &cur.as_ref()
            .map(|t| format!("{} · {}", t.artist, t.album))
            .unwrap_or_else(|| "Select a track from Library or Search".into()),
    ));
    artist_lbl.add_css_class("dim-label");
    player_box.append(&title_lbl);
    player_box.append(&artist_lbl);

    let scrubber = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 1.0, 0.005);
    scrubber.set_value(state.progress() as f64);
    scrubber.set_hexpand(true);
    {
        let eng = audio.clone();
        let ctrl = controller.clone();
        scrubber.connect_change_value(move |_, _, val| {
            let dur = ctrl.ui_state.read().map(|s| s.duration_ms).unwrap_or(0);
            if dur > 0 {
                let target = (val.clamp(0.0, 1.0) * dur as f64) as u64;
                if let Some(a) = &eng {
                    a.seek_ms(target);
                }
            }
            glib::Propagation::Proceed
        });
    }
    player_box.append(&scrubber);

    let controls = gtk::Box::new(Orientation::Horizontal, 14);
    controls.set_halign(gtk::Align::Center);

    let shuffle_btn = gtk::ToggleButton::new();
    shuffle_btn.set_icon_name("media-playlist-shuffle-symbolic");
    shuffle_btn.set_active(state.is_shuffle_enabled);
    shuffle_btn.add_css_class("flat");
    {
        let ctrl = controller.clone();
        shuffle_btn.connect_toggled(move |_| {
            ctrl.toggle_shuffle();
        });
    }

    let prev_btn = gtk::Button::from_icon_name("media-skip-backward-symbolic");
    prev_btn.add_css_class("circular");
    {
        let f = on_prev.clone();
        prev_btn.connect_clicked(move |_| f());
    }

    let play_btn = gtk::Button::from_icon_name(if state.is_playing {
        "media-playback-pause-symbolic"
    } else {
        "media-playback-start-symbolic"
    });
    play_btn.add_css_class("suggested-action");
    play_btn.add_css_class("circular");
    play_btn.set_size_request(54, 54);
    {
        let f = on_play_pause.clone();
        play_btn.connect_clicked(move |_| f());
    }

    let next_btn = gtk::Button::from_icon_name("media-skip-forward-symbolic");
    next_btn.add_css_class("circular");
    {
        let f = on_next.clone();
        next_btn.connect_clicked(move |_| f());
    }

    let repeat_btn = gtk::Button::from_icon_name("media-playlist-repeat-symbolic");
    repeat_btn.add_css_class("flat");
    repeat_btn.set_tooltip_text(Some(state.repeat_mode.label()));
    {
        let ctrl = controller.clone();
        repeat_btn.connect_clicked(move |b| {
            let mode = ctrl.cycle_repeat();
            b.set_tooltip_text(Some(mode.label()));
        });
    }

    controls.append(&shuffle_btn);
    controls.append(&prev_btn);
    controls.append(&play_btn);
    controls.append(&next_btn);
    controls.append(&repeat_btn);
    player_box.append(&controls);

    stack.add_titled_with_icon(&player_box, Some("player"), "Player", "audio-x-generic-symbolic");

    // Tab 2: Playing Next (Queue)
    let queue_scroller = gtk::ScrolledWindow::builder().vexpand(true).build();
    let queue_clamp = adw::Clamp::builder()
        .maximum_size(640)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(16)
        .margin_end(16)
        .build();
    let queue_list = gtk::ListBox::new();
    queue_list.add_css_class("boxed-list");
    queue_list.set_selection_mode(gtk::SelectionMode::None);
    for t in state.up_next_tracks().iter().take(40) {
        let row = adw::ActionRow::builder()
            .title(&*glib::markup_escape_text(&t.title))
            .subtitle(&*glib::markup_escape_text(&format!(
                "{} · {}",
                t.artist,
                t.formatted_duration()
            )))
            .activatable(true)
            .build();
        let play_cb = on_play_track.clone();
        let tc = t.clone();
        row.connect_activated(move |_| play_cb(tc.clone()));
        queue_list.append(&row);
    }
    queue_clamp.set_child(Some(&queue_list));
    queue_scroller.set_child(Some(&queue_clamp));
    stack.add_titled_with_icon(
        &queue_scroller,
        Some("queue"),
        "Playing Next",
        "view-list-symbolic",
    );

    // Tab 3: Synced Lyrics (with offset controls & LRC export)
    let lyrics_box = gtk::Box::new(Orientation::Vertical, 10);
    lyrics_box.set_margin_top(12);
    lyrics_box.set_margin_bottom(16);
    lyrics_box.set_margin_start(20);
    lyrics_box.set_margin_end(20);

    let lyr_tools = gtk::Box::new(Orientation::Horizontal, 8);
    let export_btn = gtk::Button::with_label("Export .lrc");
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
    lyrics_box.append(&lyr_tools);

    let lyr_scroller = gtk::ScrolledWindow::builder().vexpand(true).build();
    let lyr_list = gtk::Box::new(Orientation::Vertical, 10);
    if let Ok(Some(doc)) = controller.lyrics_doc.read().map(|d| d.clone()) {
        let active_idx = doc.active_line_index(state.position_ms);
        for (i, line) in doc.lines.iter().enumerate() {
            let lbl = gtk::Label::new(Some(&line.text));
            lbl.set_wrap(true);
            lbl.set_halign(gtk::Align::Start);
            if Some(i) == active_idx {
                lbl.add_css_class("title-2");
            } else {
                lbl.add_css_class("dim-label");
            }
            lyr_list.append(&lbl);
        }
    } else {
        let empty = gtk::Label::new(Some("Lyrics load automatically from Local LRC, NetEase, LRCLIB, and YouTube Music."));
        empty.add_css_class("dim-label");
        empty.set_wrap(true);
        lyr_list.append(&empty);
    }
    lyr_scroller.set_child(Some(&lyr_list));
    lyrics_box.append(&lyr_scroller);
    stack.add_titled_with_icon(
        &lyrics_box,
        Some("lyrics"),
        "Lyrics",
        "format-justify-left-symbolic",
    );

    // Tab 4: Audio Effects (DSP Rack)
    let dsp_panel = build_dsp_panel(controller.clone(), audio.clone(), toast_overlay.clone());
    stack.add_titled_with_icon(
        &dsp_panel,
        Some("dsp"),
        "Audio Effects",
        "multimedia-volume-control-symbolic",
    );

    // Tab 5: NectarLink LAN Continuity
    let nectar_panel = build_nectar_panel(controller.clone(), toast_overlay.clone());
    stack.add_titled_with_icon(
        &nectar_panel,
        Some("nectar"),
        "NectarLink",
        "network-wireless-symbolic",
    );

    toolbar.set_content(Some(&stack));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(window));
}
