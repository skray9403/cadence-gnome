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
    cover_icon: gtk::Image,
    codec_badge: gtk::Label,
    title_label: gtk::Label,
    artist_label: gtk::Label,
    elapsed_label: gtk::Label,
    total_label: gtk::Label,
    scrubber: gtk::Scale,
    play_btn: gtk::Button,
    shuffle_btn: gtk::ToggleButton,
    repeat_btn: gtk::Button,
    nectar_btn: gtk::Button,
}

impl AmberolPlayerCanvas {
    pub fn new(
        window: adw::ApplicationWindow,
        controller: AppController,
        audio: Option<CadenceAudioEngine>,
        toast_overlay: adw::ToastOverlay,
        on_prev: Rc<dyn Fn()>,
        on_play_pause: Rc<dyn Fn()>,
        on_next: Rc<dyn Fn()>,
        on_open_lyrics: Rc<dyn Fn()>,
    ) -> Self {
        let root = gtk::Box::new(Orientation::Vertical, 0);
        root.add_css_class("amberol-canvas");
        root.set_hexpand(true);
        root.set_vexpand(true);

        let clamp = adw::Clamp::builder()
            .maximum_size(460)
            .margin_top(16)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .valign(gtk::Align::Center)
            .vexpand(true)
            .build();

        let center_box = gtk::Box::new(Orientation::Vertical, 18);
        center_box.set_valign(gtk::Align::Center);

        // Centered Amberol-style rounded album art frame
        let art_overlay = gtk::Overlay::new();
        art_overlay.set_halign(gtk::Align::Center);

        let cover_frame = gtk::Box::new(Orientation::Vertical, 0);
        cover_frame.add_css_class("amberol-cover-frame");
        cover_frame.set_size_request(240, 240);
        cover_frame.set_halign(gtk::Align::Center);
        cover_frame.set_valign(gtk::Align::Center);

        let cover_icon = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        cover_icon.set_pixel_size(144);
        cover_icon.set_vexpand(true);
        cover_icon.set_valign(gtk::Align::Center);
        cover_frame.append(&cover_icon);
        art_overlay.set_child(Some(&cover_frame));

        let codec_badge = gtk::Label::new(None);
        codec_badge.add_css_class("cadence-badge");
        codec_badge.set_halign(gtk::Align::End);
        codec_badge.set_valign(gtk::Align::End);
        codec_badge.set_margin_end(12);
        codec_badge.set_margin_bottom(12);
        codec_badge.set_visible(false);
        art_overlay.add_overlay(&codec_badge);

        center_box.append(&art_overlay);

        // Track title & artist/album
        let meta_box = gtk::Box::new(Orientation::Vertical, 4);
        let title_label = gtk::Label::new(Some("Not Playing"));
        title_label.add_css_class("title-1");
        title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title_label.set_halign(gtk::Align::Center);

        let artist_label = gtk::Label::new(Some("Pick a track from Queue, Library, or Search"));
        artist_label.add_css_class("dim-label");
        artist_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        artist_label.set_halign(gtk::Align::Center);

        meta_box.append(&title_label);
        meta_box.append(&artist_label);
        center_box.append(&meta_box);

        // Amberol scrubber + tabular-nums timestamps
        let scrub_box = gtk::Box::new(Orientation::Vertical, 4);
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

        let total_label = gtk::Label::new(Some("0:00"));
        total_label.add_css_class("amberol-time-label");
        total_label.set_halign(gtk::Align::End);

        time_row.append(&elapsed_label);
        time_row.append(&total_label);
        scrub_box.append(&scrubber);
        scrub_box.append(&time_row);
        center_box.append(&scrub_box);

        // Tactile Amberol transport row
        let controls = gtk::Box::new(Orientation::Horizontal, 14);
        controls.set_halign(gtk::Align::Center);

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

        let prev_btn = gtk::Button::from_icon_name("media-skip-backward-symbolic");
        prev_btn.add_css_class("flat");
        prev_btn.add_css_class("circular");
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
        next_btn.add_css_class("circular");
        next_btn.set_tooltip_text(Some("Next"));
        {
            let f = on_next.clone();
            next_btn.connect_clicked(move |_| f());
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

        controls.append(&shuffle_btn);
        controls.append(&prev_btn);
        controls.append(&play_btn);
        controls.append(&next_btn);
        controls.append(&repeat_btn);
        center_box.append(&controls);

        // Amberol-style bottom utility strip: Volume, Lyrics, DSP Rack, NectarCast v2
        let util_row = gtk::Box::new(Orientation::Horizontal, 8);
        util_row.set_halign(gtk::Align::Center);
        util_row.set_margin_top(4);

        let vol_btn = gtk::VolumeButton::new();
        vol_btn.set_value(1.0);
        {
            let eng = audio.clone();
            vol_btn.connect_value_changed(move |_, val| {
                if let Some(a) = &eng {
                    a.set_volume(val);
                }
            });
        }

        let lyrics_btn = gtk::Button::from_icon_name("format-justify-left-symbolic");
        lyrics_btn.add_css_class("flat");
        lyrics_btn.add_css_class("circular");
        lyrics_btn.set_tooltip_text(Some("Synced Lyrics"));
        {
            let f = on_open_lyrics.clone();
            lyrics_btn.connect_clicked(move |_| f());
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

        util_row.append(&vol_btn);
        util_row.append(&lyrics_btn);
        util_row.append(&dsp_btn);
        util_row.append(&nectar_btn);
        center_box.append(&util_row);

        clamp.set_child(Some(&center_box));
        root.append(&clamp);

        Self {
            root,
            cover_icon,
            codec_badge,
            title_label,
            artist_label,
            elapsed_label,
            total_label,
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
            self.artist_label
                .set_text(&format!("{} · {}", t.artist, t.album));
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
                .set_text("Pick a track from Queue, Library, or Search");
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
        self.total_label
            .set_text(&format_mm_ss(state.duration_ms));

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
            self.root.remove_css_class(cls);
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
            self.root.add_css_class(c);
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
        .title("NectarCast v2")
        .content_width(560)
        .content_height(500)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&build_nectar_panel(controller, toast_overlay)));
    dialog.set_child(Some(&toolbar));
    dialog.present(Some(window));
}

#[allow(dead_code)]
pub fn show_now_playing_dialog(
    window: &adw::ApplicationWindow,
    controller: AppController,
    audio: Option<CadenceAudioEngine>,
    toast_overlay: adw::ToastOverlay,
    _on_play_track: Rc<dyn Fn(Track)>,
    _on_prev: Rc<dyn Fn()>,
    _on_play_pause: Rc<dyn Fn()>,
    _on_next: Rc<dyn Fn()>,
) {
    show_dsp_dialog(window, controller, audio, toast_overlay);
}

fn format_mm_ss(ms: u64) -> String {
    let total_sec = ms / 1000;
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    format!("{mins}:{secs:02}")
}
