use crate::state::AppController;
use cadence_core::{Track, YtCollection, YtCollectionDetail};
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation, glib};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchScope {
    All,
    Songs,
    Albums,
    Artists,
    Playlists,
}

impl SearchScope {
    const ALL: [(Self, &'static str); 5] = [
        (Self::All, "All"),
        (Self::Songs, "Songs"),
        (Self::Albums, "Albums"),
        (Self::Artists, "Artists"),
        (Self::Playlists, "Playlists"),
    ];
}

#[derive(Clone)]
pub struct SearchView {
    pub root: adw::NavigationView,
    pub entry: gtk::SearchEntry,
    results_list: gtk::ListBox,
    collections_list: gtk::ListBox,
    songs_hdr: gtk::Label,
    cols_hdr: gtk::Label,
    scope: Rc<Cell<SearchScope>>,
    is_catalog: Rc<Cell<bool>>,
    controller: AppController,
    toast_overlay: adw::ToastOverlay,
    on_play_track: Rc<dyn Fn(Track)>,
}

impl SearchView {
    pub fn new(
        controller: AppController,
        toast_overlay: adw::ToastOverlay,
        on_play_track: Rc<dyn Fn(Track)>,
    ) -> Self {
        let nav = adw::NavigationView::new();

        let content_root = gtk::Box::new(Orientation::Vertical, 10);
        content_root.set_margin_top(12);
        content_root.set_margin_start(12);
        content_root.set_margin_end(12);

        let entry = gtk::SearchEntry::builder()
            .placeholder_text("Search catalog or local library…")
            .hexpand(true)
            .build();

        let mode_row = gtk::Box::new(Orientation::Horizontal, 0);
        mode_row.add_css_class("linked");
        mode_row.set_homogeneous(true);
        let catalog_btn = gtk::ToggleButton::with_label("Catalog");
        catalog_btn.set_active(true);
        let local_btn = gtk::ToggleButton::with_label("Local");
        local_btn.set_group(Some(&catalog_btn));
        mode_row.append(&catalog_btn);
        mode_row.append(&local_btn);

        let scope_flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(4)
            .row_spacing(4)
            .min_children_per_line(3)
            .max_children_per_line(5)
            .build();

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(480)
            .tightening_threshold(240)
            .margin_bottom(20)
            .build();
        let content_box = gtk::Box::new(Orientation::Vertical, 12);

        let songs_hdr = gtk::Label::new(Some("Songs"));
        songs_hdr.add_css_class("title-4");
        songs_hdr.set_halign(gtk::Align::Start);

        let results_list = gtk::ListBox::new();
        results_list.add_css_class("boxed-list");
        results_list.set_selection_mode(gtk::SelectionMode::None);

        let cols_hdr = gtk::Label::new(Some("Albums, Artists & Playlists"));
        cols_hdr.add_css_class("title-4");
        cols_hdr.set_halign(gtk::Align::Start);
        cols_hdr.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let collections_list = gtk::ListBox::new();
        collections_list.add_css_class("boxed-list");
        collections_list.set_selection_mode(gtk::SelectionMode::None);

        content_box.append(&songs_hdr);
        content_box.append(&results_list);
        content_box.append(&cols_hdr);
        content_box.append(&collections_list);
        clamp.set_child(Some(&content_box));
        scroller.set_child(Some(&clamp));

        content_root.append(&entry);
        content_root.append(&mode_row);
        content_root.append(&scope_flow);
        content_root.append(&scroller);

        let root_page = adw::NavigationPage::builder()
            .title("Search")
            .child(&content_root)
            .build();
        nav.add(&root_page);

        let scope = Rc::new(Cell::new(SearchScope::All));
        let is_catalog = Rc::new(Cell::new(true));

        let view = Self {
            root: nav,
            entry: entry.clone(),
            results_list,
            collections_list,
            songs_hdr,
            cols_hdr,
            scope: scope.clone(),
            is_catalog: is_catalog.clone(),
            controller: controller.clone(),
            toast_overlay: toast_overlay.clone(),
            on_play_track,
        };

        let mut first_scope: Option<gtk::ToggleButton> = None;
        for (sc, label) in SearchScope::ALL {
            let btn = gtk::ToggleButton::with_label(label);
            btn.add_css_class("pill");
            if let Some(ref group_btn) = first_scope {
                btn.set_group(Some(group_btn));
            } else {
                btn.set_active(true);
                first_scope = Some(btn.clone());
            }
            let v_c = view.clone();
            btn.connect_toggled(move |b| {
                if b.is_active() {
                    v_c.scope.set(sc);
                    v_c.refresh(v_c.is_catalog.get());
                }
            });
            scope_flow.insert(&btn, -1);
        }

        {
            let v_c = view.clone();
            let sf = scope_flow.clone();
            catalog_btn.connect_toggled(move |b| {
                let cat = b.is_active();
                v_c.is_catalog.set(cat);
                sf.set_visible(cat);
                v_c.refresh(cat);
            });
        }

        let v_c = view.clone();
        let toasts = toast_overlay.clone();
        entry.connect_activate(move |e| {
            let q = e.text().to_string();
            if q.trim().is_empty() {
                return;
            }
            if !v_c.is_catalog.get() {
                if let Ok(mut st) = v_c.controller.ui_state.write() {
                    st.search_query = q;
                }
                v_c.refresh(false);
                return;
            }
            let rt = v_c.controller.runtime.clone();
            let ctrl = v_c.controller.clone();
            let v_inner = v_c.clone();
            let toasts_c = toasts.clone();
            let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
            rt.spawn(async move {
                let res = ctrl.search_catalog(&q).await;
                let _ = tx.send(res);
            });
            glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
                match rx.try_recv() {
                    Ok(Ok(())) => {
                        v_inner.refresh(true);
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

        view
    }

    pub fn refresh(&self, is_catalog: bool) {
        while let Some(c) = self.results_list.first_child() {
            self.results_list.remove(&c);
        }
        while let Some(c) = self.collections_list.first_child() {
            self.collections_list.remove(&c);
        }

        let state = match self.controller.ui_state.read() {
            Ok(s) => s.clone(),
            Err(_) => return,
        };
        let downloaded_ids = state.downloaded_video_ids();
        let active_scope = self.scope.get();

        let show_songs = !is_catalog || matches!(active_scope, SearchScope::All | SearchScope::Songs);
        self.songs_hdr.set_visible(show_songs);
        self.results_list.set_visible(show_songs);

        if show_songs {
            let songs = if is_catalog {
                state.yt_search_results.clone()
            } else {
                state.local_search_results()
            };

            for t in songs.iter().take(30) {
                let is_dl = t
                    .yt_video_id
                    .as_ref()
                    .map(|id| downloaded_ids.contains(id))
                    .unwrap_or(false);
                self.results_list.append(&self.make_song_row(t, is_dl));
            }
        }

        let show_cols = is_catalog && active_scope != SearchScope::Songs;
        self.cols_hdr.set_visible(show_cols);
        self.collections_list.set_visible(show_cols);

        if show_cols {
            let mut cols: Vec<YtCollection> = Vec::new();
            match active_scope {
                SearchScope::All => {
                    cols.extend(state.apple_search_playlists.iter().cloned());
                    cols.extend(state.yt_search_albums.iter().cloned());
                    cols.extend(state.yt_search_artists.iter().cloned());
                }
                SearchScope::Albums => {
                    cols.extend(state.apple_search_playlists.iter().cloned());
                    cols.extend(state.yt_search_albums.iter().cloned());
                }
                SearchScope::Artists => {
                    cols.extend(state.yt_search_artists.iter().cloned());
                }
                SearchScope::Playlists => {
                    cols.extend(state.synced_apple_playlists.iter().cloned());
                    cols.extend(state.synced_spotify_playlists.iter().cloned());
                    cols.extend(state.apple_search_playlists.iter().cloned());
                }
                SearchScope::Songs => {}
            }

            for col in cols.into_iter().take(24) {
                let row = adw::ActionRow::builder()
                    .title(&*glib::markup_escape_text(&col.title))
                    .subtitle(&*glib::markup_escape_text(&format!(
                        "{} · {}",
                        col.kind, col.subtitle
                    )))
                    .activatable(true)
                    .build();
                let chevron = gtk::Image::from_icon_name("go-next-symbolic");
                chevron.add_css_class("dim-label");
                row.add_suffix(&chevron);
                let v = self.clone();
                let col_c = col.clone();
                row.connect_activated(move |_| v.open_collection_page(col_c.clone()));
                self.collections_list.append(&row);
            }
        }
    }

    fn make_song_row(&self, t: &Track, is_downloaded: bool) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(&*glib::markup_escape_text(&t.title))
            .subtitle(&*glib::markup_escape_text(&format!("{} · {}", t.artist, t.album)))
            .activatable(true)
            .build();

        let dl_btn = gtk::Button::from_icon_name(if is_downloaded {
            "emblem-ok-symbolic"
        } else {
            "folder-download-symbolic"
        });
        dl_btn.add_css_class("flat");
        dl_btn.add_css_class("circular");
        dl_btn.set_valign(gtk::Align::Center);
        dl_btn.set_tooltip_text(Some(if is_downloaded {
            "Downloaded for offline playback"
        } else {
            "Download for offline playback"
        }));
        {
            let ctrl = self.controller.clone();
            let toasts = self.toast_overlay.clone();
            let track_c = t.clone();
            let btn_c = dl_btn.clone();
            dl_btn.connect_clicked(move |_| {
                btn_c.set_sensitive(false);
                let (tx, rx) = std::sync::mpsc::channel::<Result<String, String>>();
                let ctrl_bg = ctrl.clone();
                let t_bg = track_c.clone();
                ctrl.runtime.spawn(async move {
                    let _ = tx.send(ctrl_bg.download_track(&t_bg).await);
                });
                let toasts_c = toasts.clone();
                let btn_done = btn_c.clone();
                glib::timeout_add_local(std::time::Duration::from_millis(120), move || {
                    match rx.try_recv() {
                        Ok(Ok(msg)) => {
                            btn_done.set_icon_name("emblem-ok-symbolic");
                            btn_done.set_sensitive(true);
                            toasts_c.add_toast(adw::Toast::new(&msg));
                            glib::ControlFlow::Break
                        }
                        Ok(Err(err)) => {
                            btn_done.set_sensitive(true);
                            toasts_c.add_toast(adw::Toast::new(&err));
                            glib::ControlFlow::Break
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                        Err(_) => glib::ControlFlow::Break,
                    }
                });
            });
        }
        row.add_suffix(&dl_btn);

        let on_play = self.on_play_track.clone();
        let tc = t.clone();
        row.connect_activated(move |_| on_play(tc.clone()));
        row
    }

    pub fn open_collection_page(&self, col: YtCollection) {
        let ctrl = self.controller.clone();
        let toasts = self.toast_overlay.clone();
        let view_c = self.clone();
        let (tx, rx) = std::sync::mpsc::channel::<Result<YtCollectionDetail, String>>();
        let ctrl_bg = ctrl.clone();
        ctrl.runtime.spawn(async move {
            let _ = tx.send(ctrl_bg.open_collection(&col).await);
        });
        glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
            match rx.try_recv() {
                Ok(Ok(detail)) => {
                    view_c.push_collection_detail(detail);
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

    fn push_collection_detail(&self, detail: YtCollectionDetail) {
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

        let downloaded_ids = self
            .controller
            .ui_state
            .read()
            .map(|s| s.downloaded_video_ids())
            .unwrap_or_default();

        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);
        for t in &detail.tracks {
            let is_dl = t
                .yt_video_id
                .as_ref()
                .map(|id| downloaded_ids.contains(id))
                .unwrap_or(false);
            list.append(&self.make_song_row(t, is_dl));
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
}
