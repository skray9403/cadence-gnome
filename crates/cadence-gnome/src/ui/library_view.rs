use crate::state::AppController;
use cadence_core::{LibraryFilter, Track, YtCollection, YtCollectionDetail};
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

#[derive(Clone)]
pub struct LibraryView {
    pub root: adw::NavigationView,
    synced_list: gtk::ListBox,
    synced_heading: gtk::Label,
    tracks_list: gtk::ListBox,
    yt_picks_list: gtk::ListBox,
    stats_label: gtk::Label,
    controller: AppController,
    toast_overlay: adw::ToastOverlay,
    on_play_track: Rc<dyn Fn(Track)>,
}

impl LibraryView {
    pub fn new(
        controller: AppController,
        toast_overlay: adw::ToastOverlay,
        on_play_track: Rc<dyn Fn(Track)>,
    ) -> Self {
        let nav = adw::NavigationView::new();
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

        let synced_heading = gtk::Label::new(Some("Synced Playlists"));
        synced_heading.add_css_class("title-4");
        synced_heading.set_halign(gtk::Align::Start);
        synced_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        synced_heading.set_visible(false);

        let synced_list = gtk::ListBox::new();
        synced_list.add_css_class("boxed-list");
        synced_list.set_selection_mode(gtk::SelectionMode::None);
        synced_list.set_visible(false);

        let tracks_list = gtk::ListBox::new();
        tracks_list.add_css_class("boxed-list");
        tracks_list.set_selection_mode(gtk::SelectionMode::None);

        let yt_picks_list = gtk::ListBox::new();
        yt_picks_list.add_css_class("boxed-list");
        yt_picks_list.set_selection_mode(gtk::SelectionMode::None);

        let root_page = adw::NavigationPage::builder()
            .title("Library")
            .child(&scroller)
            .build();
        nav.add(&root_page);

        let view = Self {
            root: nav,
            synced_list: synced_list.clone(),
            synced_heading: synced_heading.clone(),
            tracks_list: tracks_list.clone(),
            yt_picks_list: yt_picks_list.clone(),
            stats_label: stats_label.clone(),
            controller: controller.clone(),
            toast_overlay: toast_overlay.clone(),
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

        vbox.append(&synced_heading);
        vbox.append(&synced_list);

        // Quick picks (YouTube Music Home)
        let yt_heading = gtk::Label::new(Some("Quick picks"));
        yt_heading.add_css_class("title-4");
        yt_heading.set_halign(gtk::Align::Start);
        yt_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
        vbox.append(&yt_heading);
        vbox.append(&yt_picks_list);

        // Local & Offline Songs
        let songs_heading = gtk::Label::new(Some("Songs & Downloads"));
        songs_heading.add_css_class("title-4");
        songs_heading.set_halign(gtk::Align::Start);
        songs_heading.set_ellipsize(gtk::pango::EllipsizeMode::End);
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

        let downloaded_ids = state.downloaded_video_ids();

        // Synced Apple Music & Spotify playlists
        clear_listbox(&self.synced_list);
        let synced: Vec<YtCollection> = state
            .synced_apple_playlists
            .iter()
            .chain(state.synced_spotify_playlists.iter())
            .cloned()
            .collect();
        let has_synced = !synced.is_empty();
        self.synced_heading.set_visible(has_synced);
        self.synced_list.set_visible(has_synced);
        for col in synced.into_iter().take(25) {
            let row = adw::ActionRow::builder()
                .title(&*glib::markup_escape_text(&col.title))
                .subtitle(&*glib::markup_escape_text(&col.subtitle))
                .activatable(true)
                .build();
            let chevron = gtk::Image::from_icon_name("go-next-symbolic");
            chevron.add_css_class("dim-label");
            row.add_suffix(&chevron);
            let v = self.clone();
            let col_c = col.clone();
            row.connect_activated(move |_| v.open_synced_playlist(col_c.clone()));
            self.synced_list.append(&row);
        }

        clear_listbox(&self.yt_picks_list);
        if state.yt_home_tracks.is_empty() {
            let empty = adw::ActionRow::builder()
                .title("No Quick picks loaded yet")
                .subtitle("Click the refresh icon above to load YouTube Music picks")
                .build();
            self.yt_picks_list.append(&empty);
        } else {
            for t in state.yt_home_tracks.iter().take(12) {
                let is_dl = t
                    .yt_video_id
                    .as_ref()
                    .map(|id| downloaded_ids.contains(id))
                    .unwrap_or(false);
                self.yt_picks_list.append(&self.make_track_row(
                    t,
                    state.favorite_ids.contains(&t.id),
                    is_dl,
                    false,
                ));
            }
        }

        clear_listbox(&self.tracks_list);
        let filtered = state.filtered_tracks();
        let is_offline_tab = state.active_filter == LibraryFilter::Offline;
        if filtered.is_empty() {
            let empty = adw::ActionRow::builder()
                .title(if is_offline_tab {
                    "No downloaded songs yet"
                } else {
                    "No tracks match this filter"
                })
                .subtitle(if is_offline_tab {
                    "Tap the download button on any track in Search or Quick picks"
                } else {
                    "Scan your ~/Music folder for FLAC, WAV, OPUS, and MP3 files"
                })
                .build();
            self.tracks_list.append(&empty);
        } else {
            for t in filtered.iter().take(150) {
                let is_dl = t
                    .yt_video_id
                    .as_ref()
                    .map(|id| downloaded_ids.contains(id))
                    .unwrap_or(false);
                self.tracks_list.append(&self.make_track_row(
                    t,
                    state.favorite_ids.contains(&t.id),
                    is_dl,
                    is_offline_tab && is_dl,
                ));
            }
        }
    }

    fn open_synced_playlist(&self, col: YtCollection) {
        let ctrl = self.controller.clone();
        let toasts = self.toast_overlay.clone();
        let v_c = self.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Result<YtCollectionDetail, String>>();
        let ctrl_bg = ctrl.clone();
        ctrl.runtime.spawn(async move {
            let _ = tx.send(ctrl_bg.open_collection(&col).await);
        });
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            match rx.try_recv() {
                Ok(Ok(detail)) => {
                    v_c.push_playlist_detail(detail);
                    glib::ControlFlow::Break
                }
                Ok(Err(err)) => {
                    toasts.add_toast(adw::Toast::new(&err));
                    glib::ControlFlow::Break
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                Err(_) => glib::ControlFlow::Break,
            }
        });
    }

    fn push_playlist_detail(&self, detail: YtCollectionDetail) {
        let toolbar = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        toolbar.add_top_bar(&header);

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

        let vbox = gtk::Box::new(Orientation::Vertical, 12);
        let title = gtk::Label::new(Some(&detail.title));
        title.add_css_class("title-3");
        title.set_halign(gtk::Align::Start);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let sub = gtk::Label::new(Some(&detail.subtitle));
        sub.add_css_class("dim-label");
        sub.set_halign(gtk::Align::Start);
        sub.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let play_all = gtk::Button::with_label("Play All");
        play_all.add_css_class("suggested-action");
        play_all.add_css_class("pill");
        play_all.set_halign(gtk::Align::Start);
        if let Some(first) = detail.tracks.first().cloned() {
            let ctrl = self.controller.clone();
            let tracks_q = detail.tracks.clone();
            let on_play = self.on_play_track.clone();
            play_all.connect_clicked(move |_| {
                if let Ok(mut st) = ctrl.ui_state.write() {
                    st.yt_queue = tracks_q.clone();
                }
                on_play(first.clone());
            });
        } else {
            play_all.set_sensitive(false);
        }

        let state = self.controller.ui_state.read().map(|s| s.clone()).unwrap_or_default();
        let downloaded_ids = state.downloaded_video_ids();

        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        for t in &detail.tracks {
            let is_dl = t
                .yt_video_id
                .as_ref()
                .map(|id| downloaded_ids.contains(id))
                .unwrap_or(false);
            list.append(&self.make_track_row(
                t,
                state.favorite_ids.contains(&t.id),
                is_dl,
                false,
            ));
        }

        vbox.append(&title);
        vbox.append(&sub);
        vbox.append(&play_all);
        vbox.append(&list);
        clamp.set_child(Some(&vbox));
        scroller.set_child(Some(&clamp));
        toolbar.set_content(Some(&scroller));

        let page = adw::NavigationPage::builder()
            .title(&detail.title)
            .child(&toolbar)
            .build();
        self.root.push(&page);
    }

    fn make_track_row(
        &self,
        track: &Track,
        is_fav: bool,
        is_downloaded: bool,
        allow_delete_download: bool,
    ) -> adw::ActionRow {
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

        if allow_delete_download {
            if let Some(vid) = track.yt_video_id.clone() {
                let del_btn = gtk::Button::from_icon_name("user-trash-symbolic");
                del_btn.add_css_class("flat");
                del_btn.add_css_class("circular");
                del_btn.set_valign(gtk::Align::Center);
                del_btn.set_tooltip_text(Some("Remove offline download"));
                let v = self.clone();
                del_btn.connect_clicked(move |_| {
                    v.controller.delete_download(&vid);
                    v.refresh();
                    v.toast_overlay.add_toast(adw::Toast::new("Removed offline download"));
                });
                row.add_suffix(&del_btn);
            }
        } else if track.yt_video_id.is_some() || track.content_uri.is_none() {
            let dl_btn = gtk::Button::from_icon_name(if is_downloaded {
                "emblem-ok-symbolic"
            } else {
                "folder-download-symbolic"
            });
            dl_btn.add_css_class("flat");
            dl_btn.add_css_class("circular");
            dl_btn.set_valign(gtk::Align::Center);
            dl_btn.set_tooltip_text(Some(if is_downloaded {
                "Downloaded"
            } else {
                "Download for offline playback"
            }));
            let v = self.clone();
            let tc = track.clone();
            let btn_c = dl_btn.clone();
            dl_btn.connect_clicked(move |_| {
                btn_c.set_sensitive(false);
                let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
                let ctrl = v.controller.clone();
                let t_bg = tc.clone();
                let ctrl_bg = ctrl.clone();
                ctrl.runtime.spawn(async move {
                    let _ = tx.send(ctrl_bg.download_track(&t_bg).await);
                });
                let v_done = v.clone();
                let btn_done = btn_c.clone();
                glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                    match rx.try_recv() {
                        Ok(Ok(msg)) => {
                            btn_done.set_icon_name("emblem-ok-symbolic");
                            btn_done.set_sensitive(true);
                            v_done.refresh();
                            v_done.toast_overlay.add_toast(adw::Toast::new(&msg));
                            glib::ControlFlow::Break
                        }
                        Ok(Err(err)) => {
                            btn_done.set_sensitive(true);
                            v_done.toast_overlay.add_toast(adw::Toast::new(&err));
                            glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                        Err(_) => glib::ControlFlow::Break,
                    }
                });
            });
            row.add_suffix(&dl_btn);
        }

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
