use crate::state::AppController;
use cadence_core::{LibraryFilter, Track};
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

#[derive(Clone)]
pub struct LibraryView {
    pub root: gtk::ScrolledWindow,
    tracks_list: gtk::ListBox,
    yt_picks_list: gtk::ListBox,
    stats_label: gtk::Label,
    controller: AppController,
    on_play_track: Rc<dyn Fn(Track)>,
}

impl LibraryView {
    pub fn new(
        controller: AppController,
        toast_overlay: adw::ToastOverlay,
        on_play_track: Rc<dyn Fn(Track)>,
    ) -> Self {
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let clamp = adw::Clamp::builder()
            .maximum_size(480)
            .tightening_threshold(240)
            .margin_top(12)
            .margin_bottom(20)
            .margin_start(12)
            .margin_end(12)
            .build();

        let vbox = gtk::Box::new(Orientation::Vertical, 14);

        // Top action strip: compact sidebar-friendly heading + icon actions
        let header_row = gtk::Box::new(Orientation::Horizontal, 6);
        let heading = gtk::Label::new(Some("Library"));
        heading.add_css_class("title-3");
        heading.set_halign(gtk::Align::Start);
        heading.set_hexpand(true);
        heading.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let yt_btn = gtk::Button::from_icon_name("view-refresh-symbolic");
        yt_btn.add_css_class("flat");
        yt_btn.add_css_class("circular");
        yt_btn.set_tooltip_text(Some("Refresh Quick picks"));

        let scan_btn = gtk::Button::from_icon_name("folder-music-symbolic");
        scan_btn.add_css_class("flat");
        scan_btn.add_css_class("circular");
        scan_btn.set_tooltip_text(Some("Scan local music"));

        header_row.append(&heading);
        header_row.append(&yt_btn);
        header_row.append(&scan_btn);
        vbox.append(&header_row);

        // Listening Recap summary banner
        let stats_box = gtk::Box::new(Orientation::Horizontal, 10);
        stats_box.add_css_class("card");
        stats_box.set_margin_top(2);
        let stats_inner = gtk::Box::new(Orientation::Vertical, 2);
        stats_inner.set_margin_top(10);
        stats_inner.set_margin_bottom(10);
        stats_inner.set_margin_start(12);
        stats_inner.set_margin_end(12);
        stats_inner.set_hexpand(true);
        let stats_title = gtk::Label::new(Some("Listening recap"));
        stats_title.add_css_class("heading");
        stats_title.set_halign(gtk::Align::Start);
        stats_title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let stats_label = gtk::Label::new(Some("0 plays · 0 min · 0 day streak"));
        stats_label.add_css_class("dim-label");
        stats_label.set_halign(gtk::Align::Start);
        stats_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        stats_inner.append(&stats_title);
        stats_inner.append(&stats_label);
        stats_box.append(&stats_inner);
        vbox.append(&stats_box);

        // Filter pills: All / Lossless / Favorites / Offline (wrapping FlowBox for narrow sidebar)
        let filter_row = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(6)
            .row_spacing(6)
            .max_children_per_line(4)
            .min_children_per_line(2)
            .build();
        let tracks_list = gtk::ListBox::new();
        tracks_list.add_css_class("boxed-list");
        tracks_list.set_selection_mode(gtk::SelectionMode::None);

        let yt_picks_list = gtk::ListBox::new();
        yt_picks_list.add_css_class("boxed-list");
        yt_picks_list.set_selection_mode(gtk::SelectionMode::None);

        let view = Self {
            root: scroller.clone(),
            tracks_list: tracks_list.clone(),
            yt_picks_list: yt_picks_list.clone(),
            stats_label: stats_label.clone(),
            controller: controller.clone(),
            on_play_track: on_play_track.clone(),
        };

        let mut first_btn: Option<gtk::ToggleButton> = None;
        for f in LibraryFilter::ALL {
            let btn = gtk::ToggleButton::with_label(f.label());
            btn.add_css_class("pill");
            if let Some(ref group_btn) = first_btn {
                btn.set_group(Some(group_btn));
            } else {
                btn.set_active(true);
                first_btn = Some(btn.clone());
            }
            let v_c = view.clone();
            btn.connect_toggled(move |b| {
                if b.is_active() {
                    v_c.controller.set_filter(f);
                    v_c.refresh();
                }
            });
            filter_row.insert(&btn, -1);
        }
        vbox.append(&filter_row);

        // Quick picks (YouTube Music Home)
        let yt_heading = gtk::Label::new(Some("Quick picks"));
        yt_heading.add_css_class("title-4");
        yt_heading.set_halign(gtk::Align::Start);
        yt_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        vbox.append(&yt_heading);
        vbox.append(&yt_picks_list);

        // Local & Offline Songs
        let songs_heading = gtk::Label::new(Some("Songs"));
        songs_heading.add_css_class("title-3");
        songs_heading.set_halign(gtk::Align::Start);
        vbox.append(&songs_heading);
        vbox.append(&tracks_list);

        {
            let v_c = view.clone();
            let toasts = toast_overlay.clone();
            scan_btn.connect_clicked(move |_| {
                let (tracks, albums) = v_c.controller.scan_local_library();
                v_c.refresh();
                toasts.add_toast(adw::Toast::new(&format!(
                    "Scanned {tracks} tracks across {albums} albums"
                )));
            });
        }

        {
            let v_c = view.clone();
            let toasts = toast_overlay.clone();
            yt_btn.connect_clicked(move |_| {
                let rt = v_c.controller.runtime.clone();
                let ctrl = v_c.controller.clone();
                let v_inner = v_c.clone();
                let toasts_c = toasts.clone();
                let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
                rt.spawn(async move {
                    let res = ctrl.refresh_yt_home().await;
                    let _ = tx.send(res);
                });
                glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                    match rx.try_recv() {
                        Ok(Ok(())) => {
                            v_inner.refresh();
                            toasts_c.add_toast(adw::Toast::new("Updated YouTube Music Quick picks"));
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

        clamp.set_child(Some(&vbox));
        scroller.set_child(Some(&clamp));
        view.refresh();
        view
    }

    pub fn refresh(&self) {
        let state = match self.controller.ui_state.read() {
            Ok(s) => s.clone(),
            Err(_) => return,
        };
        let stats = &state.listening_stats;
        self.stats_label.set_text(&format!(
            "{} plays · {} min · {} day streak",
            stats.total_plays, stats.total_minutes, stats.streak_days
        ));

        clear_listbox(&self.yt_picks_list);
        if state.yt_home_tracks.is_empty() {
            let empty = adw::ActionRow::builder()
                .title("No Quick picks loaded yet")
                .subtitle("Click \"Refresh Quick picks\" to load your YouTube Music home shelves")
                .build();
            self.yt_picks_list.append(&empty);
        } else {
            for t in state.yt_home_tracks.iter().take(12) {
                self.yt_picks_list.append(&self.make_track_row(t, state.favorite_ids.contains(&t.id)));
            }
        }

        clear_listbox(&self.tracks_list);
        let filtered = state.filtered_tracks();
        if filtered.is_empty() {
            let empty = adw::ActionRow::builder()
                .title("No tracks match this filter")
                .subtitle("Scan your ~/Music folder for FLAC, WAV, OPUS, and MP3 files")
                .build();
            self.tracks_list.append(&empty);
        } else {
            for t in filtered.iter().take(150) {
                self.tracks_list.append(&self.make_track_row(t, state.favorite_ids.contains(&t.id)));
            }
        }
    }

    fn make_track_row(&self, track: &Track, is_fav: bool) -> adw::ActionRow {
        let subtitle = if track.is_lossless {
            format!("{} · {} · LOSSLESS", track.artist, track.album)
        } else {
            format!("{} · {}", track.artist, track.album)
        };
        let row = adw::ActionRow::builder()
            .title(&*glib::markup_escape_text(&track.title))
            .subtitle(&*glib::markup_escape_text(&subtitle))
            .activatable(true)
            .build();

        let dur = gtk::Label::new(Some(&track.formatted_duration()));
        dur.add_css_class("dim-label");
        dur.add_css_class("caption");
        row.add_suffix(&dur);

        let fav_btn = gtk::Button::from_icon_name(if is_fav {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        });
        fav_btn.add_css_class("flat");
        fav_btn.set_valign(gtk::Align::Center);
        {
            let v = self.clone();
            let id = track.id;
            fav_btn.connect_clicked(move |_| {
                v.controller.toggle_favorite(id);
                v.refresh();
            });
        }
        row.add_suffix(&fav_btn);

        let on_play = self.on_play_track.clone();
        let t_clone = track.clone();
        row.connect_activated(move |_| on_play(t_clone.clone()));
        row
    }
}

fn clear_listbox(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}
