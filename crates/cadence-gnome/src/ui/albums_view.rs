use crate::state::AppController;
use cadence_core::{Album, Track};
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;
use std::rc::Rc;

#[derive(Clone)]
pub struct AlbumsView {
    pub root: adw::NavigationView,
    flow: gtk::FlowBox,
    controller: AppController,
    on_play_track: Rc<dyn Fn(Track)>,
}

impl AlbumsView {
    pub fn new(controller: AppController, on_play_track: Rc<dyn Fn(Track)>) -> Self {
        let nav = adw::NavigationView::new();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();

        let flow = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .column_spacing(14)
            .row_spacing(14)
            .homogeneous(true)
            .margin_top(16)
            .margin_bottom(24)
            .margin_start(16)
            .margin_end(16)
            .build();

        scroller.set_child(Some(&flow));
        let root_page = adw::NavigationPage::builder()
            .title("Albums")
            .child(&scroller)
            .build();
        nav.add(&root_page);

        let view = Self {
            root: nav,
            flow,
            controller,
            on_play_track,
        };
        view.refresh();
        view
    }

    pub fn refresh(&self) {
        while let Some(child) = self.flow.first_child() {
            self.flow.remove(&child);
        }
        let albums: Vec<Album> = self
            .controller
            .ui_state
            .read()
            .map(|s| s.albums.clone())
            .unwrap_or_default();

        if albums.is_empty() {
            let status = adw::StatusPage::builder()
                .icon_name("media-optical-symbolic")
                .title("No Albums Yet")
                .description("Scan your local music library from the Library tab to browse albums.")
                .build();
            self.flow.insert(&status, -1);
            return;
        }

        for album in albums {
            let card = gtk::Button::new();
            card.add_css_class("card");
            let inner = gtk::Box::new(Orientation::Vertical, 6);
            inner.set_margin_top(12);
            inner.set_margin_bottom(12);
            inner.set_margin_start(12);
            inner.set_margin_end(12);

            let art = gtk::Image::from_icon_name("media-optical-symbolic");
            art.set_pixel_size(72);

            let title = gtk::Label::new(Some(&album.title));
            title.add_css_class("heading");
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);

            let sub = gtk::Label::new(Some(&format!(
                "{} · {} tracks",
                album.artist, album.track_count
            )));
            sub.add_css_class("dim-label");
            sub.add_css_class("caption");
            sub.set_ellipsize(gtk::pango::EllipsizeMode::End);

            inner.append(&art);
            inner.append(&title);
            inner.append(&sub);
            card.set_child(Some(&inner));

            let v = self.clone();
            let alb = album.clone();
            card.connect_clicked(move |_| v.push_album_detail(&alb));
            self.flow.insert(&card, -1);
        }
    }

    fn push_album_detail(&self, album: &Album) {
        let tracks: Vec<Track> = self
            .controller
            .ui_state
            .read()
            .map(|s| {
                s.tracks
                    .iter()
                    .filter(|t| t.album_id == album.id)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();

        let toolbar = adw::ToolbarView::new();
        let header = adw::HeaderBar::new();
        toolbar.add_top_bar(&header);

        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .build();
        let clamp = adw::Clamp::builder()
            .maximum_size(720)
            .margin_top(16)
            .margin_bottom(24)
            .margin_start(16)
            .margin_end(16)
            .build();

        let vbox = gtk::Box::new(Orientation::Vertical, 14);
        let title = gtk::Label::new(Some(&album.title));
        title.add_css_class("title-2");
        title.set_halign(gtk::Align::Start);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let subtitle = gtk::Label::new(Some(&format!(
            "{} · {} songs",
            album.artist,
            tracks.len()
        )));
        subtitle.add_css_class("dim-label");
        subtitle.set_halign(gtk::Align::Start);
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let list = gtk::ListBox::new();
        list.add_css_class("boxed-list");
        list.set_selection_mode(gtk::SelectionMode::None);

        for (idx, t) in tracks.iter().enumerate() {
            let row = adw::ActionRow::builder()
                .title(&*glib::markup_escape_text(&format!("{}. {}", idx + 1, t.title)))
                .subtitle(&*glib::markup_escape_text(&t.formatted_duration()))
                .activatable(true)
                .build();
            let on_play = self.on_play_track.clone();
            let tc = t.clone();
            row.connect_activated(move |_| on_play(tc.clone()));
            list.append(&row);
        }

        vbox.append(&title);
        vbox.append(&subtitle);
        vbox.append(&list);
        clamp.set_child(Some(&vbox));
        scroller.set_child(Some(&clamp));
        toolbar.set_content(Some(&scroller));

        let page = adw::NavigationPage::builder()
            .title(&album.title)
            .child(&toolbar)
            .build();
        self.root.push(&page);
    }
}
