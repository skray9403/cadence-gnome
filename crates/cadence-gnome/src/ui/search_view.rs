use crate::state::AppController;
use cadence_core::Track;
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

#[derive(Clone)]
pub struct SearchView {
    pub root: gtk::Box,
    pub entry: gtk::SearchEntry,
    results_list: gtk::ListBox,
    collections_list: gtk::ListBox,
    controller: AppController,
    on_play_track: Rc<dyn Fn(Track)>,
}

impl SearchView {
    pub fn new(
        controller: AppController,
        toast_overlay: adw::ToastOverlay,
        on_play_track: Rc<dyn Fn(Track)>,
    ) -> Self {
        let root = gtk::Box::new(Orientation::Vertical, 12);
        root.set_margin_top(14);
        root.set_margin_start(16);
        root.set_margin_end(16);

        let entry = gtk::SearchEntry::builder()
            .placeholder_text("Search YouTube Music, Apple playlists, or local library…")
            .hexpand(true)
            .build();

        let mode_row = gtk::Box::new(Orientation::Horizontal, 8);
        let catalog_btn = gtk::ToggleButton::with_label("Catalog (YouTube & Apple)");
        catalog_btn.add_css_class("pill");
        catalog_btn.set_active(true);
        let local_btn = gtk::ToggleButton::with_label("Local Library");
        local_btn.add_css_class("pill");
        local_btn.set_group(Some(&catalog_btn));
        mode_row.append(&catalog_btn);
        mode_row.append(&local_btn);

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(820)
            .margin_bottom(24)
            .build();
        let content_box = gtk::Box::new(Orientation::Vertical, 14);

        let songs_hdr = gtk::Label::new(Some("Songs"));
        songs_hdr.add_css_class("title-3");
        songs_hdr.set_halign(gtk::Align::Start);

        let results_list = gtk::ListBox::new();
        results_list.add_css_class("boxed-list");
        results_list.set_selection_mode(gtk::SelectionMode::None);

        let cols_hdr = gtk::Label::new(Some("Albums, Artists & Apple Music Playlists"));
        cols_hdr.add_css_class("title-3");
        cols_hdr.set_halign(gtk::Align::Start);

        let collections_list = gtk::ListBox::new();
        collections_list.add_css_class("boxed-list");
        collections_list.set_selection_mode(gtk::SelectionMode::None);

        content_box.append(&songs_hdr);
        content_box.append(&results_list);
        content_box.append(&cols_hdr);
        content_box.append(&collections_list);
        clamp.set_child(Some(&content_box));
        scroller.set_child(Some(&clamp));

        root.append(&entry);
        root.append(&mode_row);
        root.append(&scroller);

        let view = Self {
            root,
            entry: entry.clone(),
            results_list,
            collections_list,
            controller: controller.clone(),
            on_play_track,
        };

        let v_c = view.clone();
        let catalog_c = catalog_btn.clone();
        let toasts = toast_overlay.clone();
        entry.connect_activate(move |e| {
            let q = e.text().to_string();
            if q.trim().is_empty() {
                return;
            }
            if !catalog_c.is_active() {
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

        let songs = if is_catalog {
            state.yt_search_results.clone()
        } else {
            state.local_search_results()
        };

        for t in songs.iter().take(30) {
            let row = adw::ActionRow::builder()
                .title(&*glib::markup_escape_text(&t.title))
                .subtitle(&*glib::markup_escape_text(&format!(
                    "{} · {}",
                    t.artist, t.album
                )))
                .activatable(true)
                .build();
            let on_play = self.on_play_track.clone();
            let tc = t.clone();
            row.connect_activated(move |_| on_play(tc.clone()));
            self.results_list.append(&row);
        }

        if is_catalog {
            for col in state
                .yt_search_albums
                .iter()
                .chain(state.yt_search_artists.iter())
                .chain(state.apple_search_playlists.iter())
                .take(20)
            {
                let row = adw::ActionRow::builder()
                    .title(&*glib::markup_escape_text(&col.title))
                    .subtitle(&*glib::markup_escape_text(&format!(
                        "{} · {}",
                        col.kind, col.subtitle
                    )))
                    .build();
                self.collections_list.append(&row);
            }
        }
    }
}
