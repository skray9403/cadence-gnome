use crate::audio::CadenceAudioEngine;
use crate::state::AppController;
use crate::ui::dsp_panel::build_dsp_panel;
use crate::ui::nectar_sheet::build_nectar_panel;
use cadence_core::{PlayerUiState, Track};
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

const TINT_CLASSES: &[&str] = &[
    "amberol-tint-terracotta",
    "amberol-tint-midnight",
    "amberol-tint-emerald",
    "amberol-tint-violet",
    "amberol-tint-amber",
];

#[derive(Clone)]
pub struct AmberolPlayerCanvas {
    pub root: gtk::Box,
    pub bottom_bar: gtk::CenterBox,
    tint_target: gtk::Widget,
    cover_icon: gtk::Image,
    codec_badge: gtk::Label,
    title_label: gtk::Label,
    artist_label: gtk::Label,
    album_label: gtk::Label,
    elapsed_label: gtk::Label,
    remaining_label: gtk::Label,
    scrubber: gtk::Scale,
    play_btn: gtk::Button,
    shuffle_btn: gtk::ToggleButton,
    repeat_btn: gtk::Button,
    nectar_btn: gtk::Button,
}

impl AmberolPlayerCanvas {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        window: adw::ApplicationWindow,
        tint_target: gtk::Widget,
        split_view: adw::OverlaySplitView,
        controller: AppController,
        audio: Option<CadenceAudioEngine>,
        toast_overlay: adw::ToastOverlay,
        on_prev: Rc<dyn Fn()>,
        on_play_pause: Rc<dyn Fn()>,
        on_next: Rc<dyn Fn()>,
        on_open_lyrics: Rc<dyn Fn()>,
    ) -> Self {
        tint_target.add_css_class("amberol-canvas");

        let root = gtk::Box::new(Orientation::Vertical, 0);
        root.set_hexpand(true);
        root.set_vexpand(true);

        let clamp = adw::Clamp::builder()
            .maximum_size(400)
            .margin_top(4)
            .margin_bottom(8)
            .margin_start(20)
            .margin_end(20)
            .hexpand(true)
            .vexpand(true)
            .build();

        let main_col = gtk::Box::new(Orientation::Vertical, 14);
        main_col.set_hexpand(true);
        main_col.set_vexpand(true);

        // 1. Dynamically scaling 1:1 square album cover art (grows on large windows, shrinks cleanly on compact windows)
        let cover_clamp = adw::Clamp::builder()
            .maximum_size(288)
            .hexpand(true)
            .vexpand(true)
            .halign(gtk::Align::Fill)
            .valign(gtk::Align::Fill)
            .build();

        let aspect = gtk::AspectFrame::builder()
            .xalign(0.5)
            .yalign(0.5)
            .ratio(1.0)
            .obey_child(false)
            .hexpand(true)
            .vexpand(true)
            .build();

        let art_overlay = gtk::Overlay::new();
        art_overlay.set_hexpand(true);
        art_overlay.set_vexpand(true);

        let cover_frame = gtk::Box::new(Orientation::Vertical, 0);
        cover_frame.add_css_class("amberol-cover-frame");
        cover_frame.set_size_request(112, 112);
        cover_frame.set_hexpand(true);
        cover_frame.set_vexpand(true);

        let cover_icon = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        cover_icon.set_pixel_size(84);
        cover_icon.set_hexpand(true);
        cover_icon.set_vexpand(true);
        cover_icon.set_halign(gtk::Align::Center);
        cover_icon.set_valign(gtk::Align::Center);
        cover_frame.append(&cover_icon);
        art_overlay.set_child(Some(&cover_frame));

        let codec_badge = gtk::Label::new(None);
        codec_badge.add_css_class("cadence-badge");
        codec_badge.set_halign(gtk::Align::End);
        codec_badge.set_valign(gtk::Align::End);
        codec_badge.set_margin_end(10);
        codec_badge.set_margin_bottom(10);
        codec_badge.set_visible(false);
        art_overlay.add_overlay(&codec_badge);

        aspect.set_child(Some(&art_overlay));
        cover_clamp.set_child(Some(&aspect));
        main_col.append(&cover_clamp);

        // 2. Centered Track Metadata (Title / Artist / Album)
        let meta_box = gtk::Box::new(Orientation::Vertical, 2);
        meta_box.set_margin_top(2);

        let title_label = gtk::Label::new(Some("Not Playing"));
        title_label.add_css_class("amberol-title");
        title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title_label.set_halign(gtk::Align::Center);

        let artist_label = gtk::Label::new(Some("Open the playlist to play a track"));
        artist_label.add_css_class("amberol-artist");
        artist_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        artist_label.set_halign(gtk::Align::Center);

        let album_label = gtk::Label::new(None);
        album_label.add_css_class("amberol-album");
        album_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        album_label.set_halign(gtk::Align::Center);
        album_label.set_visible(false);

        meta_box.append(&title_label);
        meta_box.append(&artist_label);
        meta_box.append(&album_label);
        main_col.append(&meta_box);

        // 3. Scrubber + Elapsed / Remaining Timestamps
        let scrub_box = gtk::Box::new(Orientation::Vertical, 2);
        let scrubber = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 1.0, 0.005);
        scrubber.set_draw_value(false);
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

        let time_row = gtk::Box::new(Orientation::Horizontal, 0);
        let elapsed_label = gtk::Label::new(Some("0:00"));
        elapsed_label.add_css_class("amberol-time-label");
        elapsed_label.set_halign(gtk::Align::Start);
        elapsed_label.set_hexpand(true);

        let remaining_label = gtk::Label::new(Some("-0:00"));
        remaining_label.add_css_class("amberol-time-label");
        remaining_label.set_halign(gtk::Align::End);

        time_row.append(&elapsed_label);
        time_row.append(&remaining_label);
        scrub_box.append(&scrubber);
        scrub_box.append(&time_row);
        main_col.append(&scrub_box);

        // 4. Amberol's 3-button Primary Transport Row (Prev — Play/Pause — Next)
        let controls = gtk::Box::new(Orientation::Horizontal, 18);
        controls.set_halign(gtk::Align::Center);

        let prev_btn = gtk::Button::from_icon_name("media-skip-backward-symbolic");
        prev_btn.add_css_class("flat");
        prev_btn.add_css_class("amberol-transport-btn");
        prev_btn.set_tooltip_text(Some("Previous"));
        {
            let f = on_prev.clone();
            prev_btn.connect_clicked(move |_| f());
        }

        let play_btn = gtk::Button::from_icon_name("media-playback-start-symbolic");
        play_btn.add_css_class("suggested-action");
        play_btn.add_css_class("amberol-play-btn");
        play_btn.set_tooltip_text(Some("Play / Pause"));
        {
            let f = on_play_pause.clone();
            play_btn.connect_clicked(move |_| f());
        }

        let next_btn = gtk::Button::from_icon_name("media-skip-forward-symbolic");
        next_btn.add_css_class("flat");
        next_btn.add_css_class("amberol-transport-btn");
        next_btn.set_tooltip_text(Some("Next"));
        {
            let f = on_next.clone();
            next_btn.connect_clicked(move |_| f());
        }

        controls.append(&prev_btn);
        controls.append(&play_btn);
        controls.append(&next_btn);
        main_col.append(&controls);

        // 5. Amberol's inline horizontal Volume slider
        let vol_row = gtk::Box::new(Orientation::Horizontal, 8);
        vol_row.add_css_class("amberol-volume-row");
        vol_row.set_hexpand(true);

        let mute_btn = gtk::Button::from_icon_name("audio-volume-low-symbolic");
        mute_btn.add_css_class("flat");
        mute_btn.add_css_class("circular");
        mute_btn.set_tooltip_text(Some("Mute / Unmute"));

        let vol_scale = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 1.0, 0.02);
        vol_scale.set_draw_value(false);
        vol_scale.set_hexpand(true);
        vol_scale.set_value(1.0);
        {
            let eng = audio.clone();
            let mb = mute_btn.clone();
            vol_scale.connect_value_changed(move |s| {
                let v = s.value();
                if let Some(a) = &eng {
                    a.set_volume(v);
                }
                mb.set_icon_name(if v <= 0.01 {
                    "audio-volume-muted-symbolic"
                } else {
                    "audio-volume-low-symbolic"
                });
            });
        }
        {
            let vs = vol_scale.clone();
            mute_btn.connect_clicked(move |_| {
                if vs.value() > 0.01 {
                    vs.set_value(0.0);
                } else {
                    vs.set_value(1.0);
                }
            });
        }

        let vol_high = gtk::Image::from_icon_name("audio-volume-high-symbolic");
        vol_high.add_css_class("dim-label");

        vol_row.append(&mute_btn);
        vol_row.append(&vol_scale);
        vol_row.append(&vol_high);
        main_col.append(&vol_row);

        clamp.set_child(Some(&main_col));
        root.append(&clamp);

        // 6. Amberol Bottom Action Bar (Playlist/Lyrics on left; Shuffle/Repeat/DSP/NectarCast on right)
        let bottom_bar = gtk::CenterBox::new();
        bottom_bar.add_css_class("amberol-bottom-bar");

        let left_actions = gtk::Box::new(Orientation::Horizontal, 4);
        let playlist_toggle = gtk::ToggleButton::new();
        playlist_toggle.set_icon_name("view-list-symbolic");
        playlist_toggle.add_css_class("flat");
        playlist_toggle.add_css_class("circular");
        playlist_toggle.set_tooltip_text(Some("Toggle Playlist & Library"));
        split_view
            .bind_property("show-sidebar", &playlist_toggle, "active")
            .bidirectional()
            .sync_create()
            .build();

        let lyrics_btn = gtk::Button::from_icon_name("format-justify-left-symbolic");
        lyrics_btn.add_css_class("flat");
        lyrics_btn.add_css_class("circular");
        lyrics_btn.set_tooltip_text(Some("Synced Lyrics"));
        {
            let f = on_open_lyrics.clone();
            lyrics_btn.connect_clicked(move |_| f());
        }

        left_actions.append(&playlist_toggle);
        left_actions.append(&lyrics_btn);
        bottom_bar.set_start_widget(Some(&left_actions));

        let right_actions = gtk::Box::new(Orientation::Horizontal, 4);

        let shuffle_btn = gtk::ToggleButton::new();
        shuffle_btn.set_icon_name("media-playlist-shuffle-symbolic");
        shuffle_btn.add_css_class("flat");
        shuffle_btn.add_css_class("circular");
        shuffle_btn.set_tooltip_text(Some("Shuffle"));
        {
            let ctrl = controller.clone();
            shuffle_btn.connect_toggled(move |_| {
                ctrl.toggle_shuffle();
            });
        }

        let repeat_btn = gtk::Button::from_icon_name("media-playlist-repeat-symbolic");
        repeat_btn.add_css_class("flat");
        repeat_btn.add_css_class("circular");
        repeat_btn.set_tooltip_text(Some("Repeat: Off"));
        {
            let ctrl = controller.clone();
            repeat_btn.connect_clicked(move |b| {
                let mode = ctrl.cycle_repeat();
                b.set_tooltip_text(Some(mode.label()));
            });
        }

        let dsp_btn = gtk::Button::from_icon_name("multimedia-equalizer-symbolic");
        dsp_btn.add_css_class("flat");
        dsp_btn.add_css_class("circular");
        dsp_btn.set_tooltip_text(Some("64-bit DSP & AutoEQ"));
        {
            let win = window.clone();
            let ctrl = controller.clone();
            let eng = audio.clone();
            let toasts = toast_overlay.clone();
            dsp_btn.connect_clicked(move |_| {
                show_dsp_dialog(&win, ctrl.clone(), eng.clone(), toasts.clone());
            });
        }

        let nectar_btn = gtk::Button::from_icon_name("network-wireless-symbolic");
        nectar_btn.add_css_class("flat");
        nectar_btn.add_css_class("circular");
        nectar_btn.set_tooltip_text(Some("NectarCast v2 Continuity"));
        {
            let win = window.clone();
            let ctrl = controller.clone();
            let toasts = toast_overlay.clone();
            nectar_btn.connect_clicked(move |_| {
                show_nectar_dialog(&win, ctrl.clone(), toasts.clone());
            });
        }

        right_actions.append(&shuffle_btn);
        right_actions.append(&repeat_btn);
        right_actions.append(&dsp_btn);
        right_actions.append(&nectar_btn);
        bottom_bar.set_end_widget(Some(&right_actions));

        Self {
            root,
            bottom_bar,
            tint_target,
            cover_icon,
            codec_badge,
            title_label,
            artist_label,
            album_label,
            elapsed_label,
            remaining_label,
            scrubber,
            play_btn,
            shuffle_btn,
            repeat_btn,
            nectar_btn,
        }
    }

    pub fn update(&self, state: &PlayerUiState, nectar_peer_count: usize) {
        if let Some(t) = state.current_track.as_ref() {
            self.title_label.set_text(&t.title);
            self.artist_label.set_text(&t.artist);
            if !t.album.is_empty() {
                self.album_label.set_text(&t.album);
                self.album_label.set_visible(true);
            } else {
                self.album_label.set_visible(false);
            }
            self.codec_badge.set_text(&t.codec_label);
            self.codec_badge.set_visible(!t.codec_label.is_empty());
            self.cover_icon.set_icon_name(if t.is_lossless {
                Some("media-optical-symbolic")
            } else {
                Some("audio-x-generic-symbolic")
            });
            self.apply_palette_tint(&t.palette_key);
        } else {
            self.title_label.set_text("Not Playing");
            self.artist_label
                .set_text("Open the playlist to play a track");
            self.album_label.set_visible(false);
            self.codec_badge.set_visible(false);
            self.cover_icon.set_icon_name(Some("audio-x-generic-symbolic"));
            self.apply_palette_tint("");
        }

        self.play_btn.set_icon_name(if state.is_playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
        self.scrubber.set_value(state.progress() as f64);
        self.elapsed_label
            .set_text(&format_mm_ss(state.position_ms));
        let remaining_ms = state.duration_ms.saturating_sub(state.position_ms);
        self.remaining_label
            .set_text(&format!("-{}", format_mm_ss(remaining_ms)));

        if self.shuffle_btn.is_active() != state.is_shuffle_enabled {
            self.shuffle_btn.set_active(state.is_shuffle_enabled);
        }
        self.repeat_btn
            .set_tooltip_text(Some(state.repeat_mode.label()));

        if nectar_peer_count > 0 {
            self.nectar_btn.add_css_class("cadence-nectar-active");
            self.nectar_btn.set_tooltip_text(Some(&format!(
                "NectarCast v2 ({nectar_peer_count} device{} nearby)",
                if nectar_peer_count == 1 { "" } else { "s" }
            )));
        } else {
            self.nectar_btn.remove_css_class("cadence-nectar-active");
            self.nectar_btn
                .set_tooltip_text(Some("NectarCast v2 Continuity"));
        }
    }

    fn apply_palette_tint(&self, palette_key: &str) {
        for cls in TINT_CLASSES {
            self.tint_target.remove_css_class(cls);
        }
        let cls = match palette_key {
            "terracotta" | "warm" | "coral" => Some("amberol-tint-terracotta"),
            "midnight" | "ocean" | "cobalt" => Some("amberol-tint-midnight"),
            "emerald" | "forest" | "mint" => Some("amberol-tint-emerald"),
            "violet" | "plum" | "amethyst" => Some("amberol-tint-violet"),
            "amber" | "gold" | "ochre" => Some("amberol-tint-amber"),
            _ => None,
        };
        if let Some(c) = cls {
            self.tint_target.add_css_class(c);
        }
    }
}

pub fn show_dsp_dialog(
    window: &adw::ApplicationWindow,
    controller: AppController,
    audio: Option<CadenceAudioEngine>,
    toast_overlay: adw::ToastOverlay,
) {
    let dialog = adw::Dialog::builder()
        .title("64-bit Audio Effects & AutoEQ")
        .content_width(600)
        .content_height(560)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&build_dsp_panel(controller, audio, toast_overlay)));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(window));
}

pub fn show_nectar_dialog(
    window: &adw::ApplicationWindow,
    controller: AppController,
    toast_overlay: adw::ToastOverlay,
) {
    let dialog = adw::Dialog::builder()
        .title("NectarCast v2 Continuity")
        .content_width(480)
        .content_height(520)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&build_nectar_panel(controller, toast_overlay)));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(window));
}

pub fn format_mm_ss(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

pub fn track_summary(t: &Track) -> String {
    format!("{} — {} ({})", t.title, t.artist, t.formatted_duration())
}
