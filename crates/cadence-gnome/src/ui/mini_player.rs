use cadence_core::Track;
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};

#[derive(Clone)]
pub struct MiniPlayerBar {
    pub root: gtk::Box,
    title_label: gtk::Label,
    subtitle_label: gtk::Label,
    codec_label: gtk::Label,
    play_btn: gtk::Button,
    progress_bar: gtk::ProgressBar,
}

impl MiniPlayerBar {
    pub fn new(
        on_open_now_playing: impl Fn() + 'static,
        on_prev: impl Fn() + 'static,
        on_play_pause: impl Fn() + 'static,
        on_next: impl Fn() + 'static,
    ) -> Self {
        let root = gtk::Box::new(Orientation::Vertical, 0);
        root.add_css_class("cadence-mini-player");

        let progress_bar = gtk::ProgressBar::new();
        progress_bar.add_css_class("osd");
        progress_bar.set_fraction(0.0);
        root.append(&progress_bar);

        let row = gtk::Box::new(Orientation::Horizontal, 12);
        row.set_margin_top(8);
        row.set_margin_bottom(8);
        row.set_margin_start(14);
        row.set_margin_end(14);

        // Clicking metadata opens Now Playing; transport buttons stay strictly isolated.
        let meta_btn = gtk::Button::new();
        meta_btn.add_css_class("flat");
        meta_btn.set_hexpand(true);

        let meta_box = gtk::Box::new(Orientation::Horizontal, 12);
        let art_icon = gtk::Image::from_icon_name("audio-x-generic-symbolic");
        art_icon.set_pixel_size(36);
        art_icon.add_css_class("cadence-mini-art");

        let text_col = gtk::Box::new(Orientation::Vertical, 2);
        text_col.set_valign(gtk::Align::Center);
        let title_label = gtk::Label::new(Some("Not Playing"));
        title_label.set_halign(gtk::Align::Start);
        title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title_label.add_css_class("heading");

        let sub_row = gtk::Box::new(Orientation::Horizontal, 8);
        let subtitle_label = gtk::Label::new(Some("Pick a track from Library or Search"));
        subtitle_label.set_halign(gtk::Align::Start);
        subtitle_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        subtitle_label.add_css_class("dim-label");
        subtitle_label.add_css_class("caption");

        let codec_label = gtk::Label::new(None);
        codec_label.add_css_class("cadence-badge");
        codec_label.set_visible(false);

        sub_row.append(&subtitle_label);
        sub_row.append(&codec_label);
        text_col.append(&title_label);
        text_col.append(&sub_row);

        meta_box.append(&art_icon);
        meta_box.append(&text_col);
        meta_btn.set_child(Some(&meta_box));
        meta_btn.connect_clicked(move |_| on_open_now_playing());

        let controls = gtk::Box::new(Orientation::Horizontal, 4);
        controls.set_valign(gtk::Align::Center);

        let prev_btn = gtk::Button::from_icon_name("media-skip-backward-symbolic");
        prev_btn.add_css_class("flat");
        prev_btn.set_tooltip_text(Some("Previous"));
        prev_btn.connect_clicked(move |_| on_prev());

        let play_btn = gtk::Button::from_icon_name("media-playback-start-symbolic");
        play_btn.add_css_class("suggested-action");
        play_btn.add_css_class("circular");
        play_btn.set_tooltip_text(Some("Play / Pause"));
        play_btn.connect_clicked(move |_| on_play_pause());

        let next_btn = gtk::Button::from_icon_name("media-skip-forward-symbolic");
        next_btn.add_css_class("flat");
        next_btn.set_tooltip_text(Some("Next"));
        next_btn.connect_clicked(move |_| on_next());

        controls.append(&prev_btn);
        controls.append(&play_btn);
        controls.append(&next_btn);

        row.append(&meta_btn);
        row.append(&controls);
        root.append(&row);

        Self {
            root,
            title_label,
            subtitle_label,
            codec_label,
            play_btn,
            progress_bar,
        }
    }

    pub fn update(&self, track: Option<&Track>, is_playing: bool, progress: f64) {
        if let Some(t) = track {
            self.title_label.set_text(&t.title);
            self.subtitle_label.set_text(&format!("{} · {}", t.artist, t.album));
            self.codec_label.set_text(&t.codec_label);
            self.codec_label.set_visible(!t.codec_label.is_empty());
        } else {
            self.title_label.set_text("Not Playing");
            self.subtitle_label.set_text("Pick a track from Library or Search");
            self.codec_label.set_visible(false);
        }
        self.play_btn.set_icon_name(if is_playing {
            "media-playback-pause-symbolic"
        } else {
            "media-playback-start-symbolic"
        });
        self.progress_bar.set_fraction(progress.clamp(0.0, 1.0));
    }
}
