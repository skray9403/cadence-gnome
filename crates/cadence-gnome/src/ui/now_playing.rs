use crate::audio::CadenceAudioEngine;
use crate::state::AppController;
use crate::ui::cover_picture::{
    CoverPicture, CoverSize, amberol_recolor_css, extract_amberol_palette, fetch_cover_bytes,
};
use crate::ui::dsp_panel::build_dsp_panel;
use crate::ui::marquee::Marquee;
use crate::ui::nectar_sheet::build_nectar_panel;
use crate::ui::waveform_view::{WaveformView, musical_peaks_for_seed};
use cadence_core::{PlayerUiState, RepeatMode, Track};
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation, gdk, gio, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub struct AmberolPlayerCanvas {
    pub root: gtk::Box,
    cover_stack: gtk::Stack,
    cover_picture: CoverPicture,
    cover_fallback_icon: gtk::Image,
    codec_badge: gtk::Label,
    waveform_view: WaveformView,
    title_label: Marquee,
    artist_label: Marquee,
    album_label: Marquee,
    elapsed_label: gtk::Label,
    remaining_label: gtk::Label,
    play_btn: gtk::Button,
    shuffle_btn: gtk::ToggleButton,
    repeat_btn: gtk::Button,
    recolor_provider: gtk::CssProvider,
    controller: AppController,
    last_track_key: Rc<RefCell<String>>,
}

impl AmberolPlayerCanvas {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        window: adw::ApplicationWindow,
        recolor_provider: gtk::CssProvider,
        split_view: adw::OverlaySplitView,
        controller: AppController,
        audio: Option<CadenceAudioEngine>,
        toast_overlay: adw::ToastOverlay,
        primary_menu: gio::Menu,
        on_prev: Rc<dyn Fn()>,
        on_play_pause: Rc<dyn Fn()>,
        on_next: Rc<dyn Fn()>,
    ) -> Self {
        let root = gtk::Box::new(Orientation::Vertical, 6);
        root.add_css_class("main-box");
        root.set_valign(gtk::Align::Center);
        root.set_halign(gtk::Align::Center);
        root.set_vexpand(true);
        root.set_hexpand(true);

        // 1. Upstream Amberol 192x192 SongCover (real CoverPicture + fallback card + lossless badge)
        let cover_wrap = gtk::Box::new(Orientation::Vertical, 0);
        cover_wrap.add_css_class("amberol-cover-wrap");
        cover_wrap.set_halign(gtk::Align::Center);

        let art_overlay = gtk::Overlay::new();
        art_overlay.set_halign(gtk::Align::Center);

        let cover_stack = gtk::Stack::new();
        cover_stack.set_transition_type(gtk::StackTransitionType::Crossfade);
        cover_stack.set_transition_duration(220);

        let fallback_box = gtk::Box::new(Orientation::Vertical, 0);
        fallback_box.add_css_class("amberol-cover-placeholder");
        fallback_box.set_size_request(192, 192);
        let cover_fallback_icon = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        cover_fallback_icon.set_pixel_size(96);
        cover_fallback_icon.set_hexpand(true);
        cover_fallback_icon.set_vexpand(true);
        cover_fallback_icon.set_halign(gtk::Align::Center);
        cover_fallback_icon.set_valign(gtk::Align::Center);
        fallback_box.append(&cover_fallback_icon);

        let cover_picture = CoverPicture::new(CoverSize::Large);
        cover_picture.set_halign(gtk::Align::Center);
        cover_picture.set_valign(gtk::Align::Center);

        cover_stack.add_named(&fallback_box, Some("placeholder"));
        cover_stack.add_named(&cover_picture, Some("cover"));
        cover_stack.set_visible_child_name("placeholder");
        art_overlay.set_child(Some(&cover_stack));

        let codec_badge = gtk::Label::new(None);
        codec_badge.add_css_class("cadence-badge");
        codec_badge.set_halign(gtk::Align::End);
        codec_badge.set_valign(gtk::Align::End);
        codec_badge.set_margin_end(14);
        codec_badge.set_margin_bottom(14);
        codec_badge.set_visible(false);
        art_overlay.add_overlay(&codec_badge);

        cover_wrap.append(&art_overlay);
        root.append(&cover_wrap);

        // 2. Upstream Amberol WaveformView (256x48) + Elapsed / Remaining Timestamps
        let wave_col = gtk::Box::new(Orientation::Vertical, 2);
        wave_col.set_width_request(256);
        wave_col.set_halign(gtk::Align::Center);

        let wave_holder = gtk::Box::new(Orientation::Horizontal, 0);
        wave_holder.set_halign(gtk::Align::Center);

        let waveform_view = WaveformView::new();
        {
            let eng = audio.clone();
            let ctrl = controller.clone();
            waveform_view.connect_local("position-changed", false, move |values| {
                if let Ok(pos) = values[1].get::<f64>() {
                    let dur = ctrl.ui_state.read().map(|s| s.duration_ms).unwrap_or(0);
                    if dur > 0 {
                        let target = (pos.clamp(0.0, 1.0) * dur as f64) as u64;
                        if let Some(a) = &eng {
                            a.seek_ms(target);
                        }
                    }
                }
                None
            });
        }
        wave_holder.append(&waveform_view);
        wave_col.append(&wave_holder);

        let time_row = gtk::CenterBox::new();
        time_row.set_width_request(256);
        time_row.set_halign(gtk::Align::Center);

        let elapsed_label = gtk::Label::new(Some("0:00"));
        elapsed_label.add_css_class("caption");
        elapsed_label.add_css_class("numeric");

        let remaining_label = gtk::Label::new(Some("\u{200e}\u{2212}0:00"));
        remaining_label.add_css_class("caption");
        remaining_label.add_css_class("numeric");

        time_row.set_start_widget(Some(&elapsed_label));
        time_row.set_end_widget(Some(&remaining_label));
        wave_col.append(&time_row);
        root.append(&wave_col);

        // 3. Upstream Amberol SongDetails with scrolling Marquee labels
        let meta_box = gtk::Box::new(Orientation::Vertical, 2);
        meta_box.add_css_class("amberol-song-details");
        meta_box.set_halign(gtk::Align::Center);

        let title_label = Marquee::new(22);
        title_label.add_css_class("song-title");
        title_label.set_text("Not Playing");

        let artist_label = Marquee::new(28);
        artist_label.add_css_class("song-artist");
        artist_label.set_text("Open the playlist or Search to play");

        let album_label = Marquee::new(30);
        album_label.add_css_class("song-album");
        album_label.set_visible(false);

        meta_box.append(&title_label);
        meta_box.append(&artist_label);
        meta_box.append(&album_label);
        root.append(&meta_box);

        // 4. Upstream Amberol PlaybackControl (256px wide block)
        let playback_box = gtk::Box::new(Orientation::Vertical, 8);
        playback_box.add_css_class("amberol-playback-control");
        playback_box.set_width_request(256);
        playback_box.set_halign(gtk::Align::Center);

        // 4a. Primary 3-button transport row (Prev — Play/Pause — Next)
        let controls = gtk::Box::new(Orientation::Horizontal, 24);
        controls.set_halign(gtk::Align::Center);
        controls.set_hexpand(true);

        let prev_btn = gtk::Button::from_icon_name("media-skip-backward-symbolic");
        prev_btn.add_css_class("circular");
        prev_btn.set_valign(gtk::Align::Center);
        prev_btn.set_tooltip_text(Some("Play the Previous Song"));
        {
            let f = on_prev.clone();
            prev_btn.connect_clicked(move |_| f());
        }

        let play_btn = gtk::Button::from_icon_name("media-playback-start-symbolic");
        play_btn.add_css_class("circular");
        play_btn.add_css_class("large");
        play_btn.set_valign(gtk::Align::Center);
        play_btn.set_tooltip_text(Some("Toggle Play"));
        {
            let f = on_play_pause.clone();
            play_btn.connect_clicked(move |_| f());
        }

        let next_btn = gtk::Button::from_icon_name("media-skip-forward-symbolic");
        next_btn.add_css_class("circular");
        next_btn.set_valign(gtk::Align::Center);
        next_btn.set_tooltip_text(Some("Play the Next Song"));
        {
            let f = on_next.clone();
            next_btn.connect_clicked(move |_| f());
        }

        controls.append(&prev_btn);
        controls.append(&play_btn);
        controls.append(&next_btn);
        playback_box.append(&controls);

        // 4b. Upstream Amberol VolumeControl
        let vol_row = gtk::Box::new(Orientation::Horizontal, 4);
        vol_row.add_css_class("amberol-volume-row");
        vol_row.set_hexpand(true);

        let mute_btn = gtk::Button::from_icon_name("audio-volume-low-symbolic");
        mute_btn.add_css_class("flat");
        mute_btn.add_css_class("circular");
        mute_btn.set_valign(gtk::Align::Center);
        mute_btn.set_tooltip_text(Some("Mute / Unmute"));

        let vol_scale = gtk::Scale::with_range(Orientation::Horizontal, 0.0, 1.0, 0.02);
        vol_scale.set_draw_value(false);
        vol_scale.set_hexpand(true);
        vol_scale.set_margin_end(6);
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
        vol_high.set_margin_end(10);

        vol_row.append(&mute_btn);
        vol_row.append(&vol_scale);
        vol_row.append(&vol_high);
        playback_box.append(&vol_row);

        // 4c. Upstream Amberol Bottom Control Strip:
        // Start: [Playlist Toggle, Shuffle] | End: [Repeat, Primary Menu (Up)]
        let bottom_strip = gtk::CenterBox::new();

        let start_box = gtk::Box::new(Orientation::Horizontal, 12);
        start_box.set_halign(gtk::Align::Start);
        start_box.set_margin_end(18);

        let playlist_btn = gtk::ToggleButton::new();
        playlist_btn.set_icon_name("view-list-symbolic");
        playlist_btn.add_css_class("circular");
        playlist_btn.set_valign(gtk::Align::Center);
        playlist_btn.set_tooltip_text(Some("Toggle Playlist & Library"));
        split_view
            .bind_property("show-sidebar", &playlist_btn, "active")
            .bidirectional()
            .sync_create()
            .build();

        let shuffle_btn = gtk::ToggleButton::new();
        shuffle_btn.set_icon_name("media-playlist-shuffle-symbolic");
        shuffle_btn.add_css_class("circular");
        shuffle_btn.set_valign(gtk::Align::Center);
        shuffle_btn.set_tooltip_text(Some("Shuffle the Playlist"));
        {
            let ctrl = controller.clone();
            shuffle_btn.connect_toggled(move |_| {
                ctrl.toggle_shuffle();
            });
        }

        start_box.append(&playlist_btn);
        start_box.append(&shuffle_btn);
        bottom_strip.set_start_widget(Some(&start_box));

        let end_box = gtk::Box::new(Orientation::Horizontal, 12);
        end_box.set_halign(gtk::Align::End);
        end_box.set_margin_start(18);

        let repeat_btn = gtk::Button::from_icon_name("media-playlist-consecutive-symbolic");
        repeat_btn.add_css_class("circular");
        repeat_btn.set_valign(gtk::Align::Center);
        repeat_btn.set_tooltip_text(Some("Enable Repeat"));
        {
            let ctrl = controller.clone();
            repeat_btn.connect_clicked(move |b| {
                let mode = ctrl.cycle_repeat();
                b.set_tooltip_text(Some(mode.label()));
                b.set_icon_name(repeat_icon_name(mode));
            });
        }

        let menu_btn = gtk::MenuButton::builder()
            .menu_model(&primary_menu)
            .icon_name("open-menu-symbolic")
            .primary(true)
            .halign(gtk::Align::End)
            .valign(gtk::Align::Center)
            .tooltip_text("Main Menu (DSP, NectarCast, Lyrics, Settings)")
            .direction(gtk::ArrowType::Up)
            .build();
        menu_btn.add_css_class("circular");

        end_box.append(&repeat_btn);
        end_box.append(&menu_btn);
        bottom_strip.set_end_widget(Some(&end_box));

        playback_box.append(&bottom_strip);
        root.append(&playback_box);

        // Silence unused parameter warning when dialogs are launched from menu actions
        let _ = (&window, &toast_overlay);

        Self {
            root,
            cover_stack,
            cover_picture,
            cover_fallback_icon,
            codec_badge,
            waveform_view,
            title_label,
            artist_label,
            album_label,
            elapsed_label,
            remaining_label,
            play_btn,
            shuffle_btn,
            repeat_btn,
            recolor_provider,
            controller,
            last_track_key: Rc::new(RefCell::new(String::new())),
        }
    }

    pub fn update(&self, state: &PlayerUiState, _nectar_peer_count: usize) {
        if let Some(t) = state.current_track.as_ref() {
            let track_key = format!(
                "{}|{}|{}|{}",
                t.id,
                t.title,
                t.content_uri.as_deref().unwrap_or(""),
                t.art_uri.as_deref().unwrap_or("")
            );
            let track_changed = *self.last_track_key.borrow() != track_key;

            if track_changed {
                *self.last_track_key.borrow_mut() = track_key;
                self.title_label.set_text(&t.title);
                self.artist_label.set_text(&t.artist);
                if !t.album.is_empty() {
                    self.album_label.set_text(&t.album);
                    self.album_label.set_visible(true);
                } else {
                    self.album_label.set_visible(false);
                }
                self.cover_fallback_icon.set_icon_name(if t.is_lossless {
                    Some("media-optical-symbolic")
                } else {
                    Some("audio-x-generic-symbolic")
                });
                self.cover_stack.set_visible_child_name("placeholder");
                self.apply_fallback_palette(&t.palette_key);

                // Animate Amberol waveform for this track
                let seed = format!("{}-{}-{}", t.title, t.artist, t.album);
                self.waveform_view
                    .set_peaks(Some(musical_peaks_for_seed(&seed)));

                // Asynchronously load real cover art (local embedded tag or remote art_uri)
                // and run Amberol color-thief dynamic window recoloring
                self.load_cover_and_recolor(t.content_uri.clone(), t.art_uri.clone());
            }

            self.codec_badge.set_text(&t.codec_label);
            self.codec_badge.set_visible(!t.codec_label.is_empty());
        } else if !self.last_track_key.borrow().is_empty() {
            self.last_track_key.borrow_mut().clear();
            self.title_label.set_text("Not Playing");
            self.artist_label
                .set_text("Open the playlist or Search to play");
            self.album_label.set_visible(false);
            self.codec_badge.set_visible(false);
            self.cover_picture.set_cover(None);
            self.cover_stack.set_visible_child_name("placeholder");
            self.waveform_view.set_peaks(None);
            self.apply_fallback_palette("");
        }

        self.play_btn.set_icon_name(if state.is_playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
        self.waveform_view.set_position(state.progress() as f64);
        self.elapsed_label
            .set_text(&format_mm_ss(state.position_ms));
        let remaining_ms = state.duration_ms.saturating_sub(state.position_ms);
        self.remaining_label
            .set_text(&format!("\u{200e}\u{2212}{}", format_mm_ss(remaining_ms)));

        if self.shuffle_btn.is_active() != state.is_shuffle_enabled {
            self.shuffle_btn.set_active(state.is_shuffle_enabled);
        }
        self.repeat_btn
            .set_tooltip_text(Some(state.repeat_mode.label()));
        self.repeat_btn
            .set_icon_name(repeat_icon_name(state.repeat_mode));
    }

    fn load_cover_and_recolor(&self, content_uri: Option<String>, art_uri: Option<String>) {
        let (tx, rx) = std::sync::mpsc::channel::<Option<Vec<u8>>>();
        self.controller.runtime.spawn(async move {
            let bytes = fetch_cover_bytes(content_uri, art_uri).await;
            let _ = tx.send(bytes);
        });

        let cover_picture = self.cover_picture.clone();
        let cover_stack = self.cover_stack.clone();
        let recolor_provider = self.recolor_provider.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(60), move || {
            match rx.try_recv() {
                Ok(Some(bytes)) => {
                    let gbytes = glib::Bytes::from_owned(bytes);
                    if let Ok(texture) = gdk::Texture::from_bytes(&gbytes) {
                        cover_picture.set_cover(Some(&texture));
                        cover_stack.set_visible_child_name("cover");
                        if let Some(palette) = extract_amberol_palette(&texture) {
                            recolor_provider.load_from_string(&amberol_recolor_css(palette));
                        }
                    }
                    glib::ControlFlow::Break
                }
                Ok(None) => glib::ControlFlow::Break,
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(_) => glib::ControlFlow::Break,
            }
        });
    }

    fn apply_fallback_palette(&self, palette_key: &str) {
        let colors = match palette_key {
            "terracotta" | "warm" | "coral" => [(214, 96, 62), (186, 68, 52), (235, 134, 86)],
            "midnight" | "ocean" | "cobalt" => [(53, 132, 228), (28, 113, 216), (98, 160, 234)],
            "emerald" | "forest" | "mint" => [(46, 194, 126), (38, 162, 105), (87, 227, 137)],
            "violet" | "plum" | "amethyst" => [(145, 65, 172), (129, 61, 156), (192, 97, 203)],
            "amber" | "gold" | "ochre" => [(229, 165, 10), (230, 97, 0), (246, 211, 45)],
            _ => [(53, 132, 228), (98, 160, 234), (28, 113, 216)],
        };
        self.recolor_provider
            .load_from_string(&amberol_recolor_css(colors));
    }
}

fn repeat_icon_name(mode: RepeatMode) -> &'static str {
    match mode {
        RepeatMode::Off => "media-playlist-consecutive-symbolic",
        RepeatMode::All => "media-playlist-repeat-symbolic",
        RepeatMode::One => "media-playlist-repeat-song-symbolic",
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
