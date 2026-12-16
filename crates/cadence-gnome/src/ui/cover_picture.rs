// SPDX-FileCopyrightText: 2022  Emmanuele Bassi
// SPDX-License-Identifier: GPL-3.0-or-later

// Ported from upstream Amberol (https://gitlab.gnome.org/World/amberol)
// with Cadence local-tag (lofty) + streaming cover art loading and color-thief recoloring.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::sync::OnceLock;

use color_thief::{ColorFormat, get_palette};
use gtk4::{self as gtk, gdk, gio, glib, graphene, gsk, prelude::*, subclass::prelude::*};
use lofty::prelude::TaggedFileExt;

#[derive(Clone, Copy, Debug, glib::Enum, PartialEq, Default)]
#[enum_type(name = "CadenceAmberolCoverSize")]
pub enum CoverSize {
    #[default]
    Large = 0,
    Small = 1,
}

mod imp {
    use glib::{ParamSpec, ParamSpecEnum, ParamSpecObject, Value};

    use super::*;

    const LARGE_SIZE: i32 = 192;
    const SMALL_SIZE: i32 = 48;

    #[derive(Debug, Default)]
    pub struct CoverPicture {
        pub cover: RefCell<Option<gdk::Texture>>,
        pub cover_size: Cell<CoverSize>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for CoverPicture {
        const NAME: &'static str = "CadenceAmberolCoverPicture";
        type Type = super::CoverPicture;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("picture");
            klass.set_accessible_role(gtk::AccessibleRole::Img);
        }
    }

    impl ObjectImpl for CoverPicture {
        fn constructed(&self) {
            self.parent_constructed();

            self.obj().add_css_class("cover");
            self.obj().set_overflow(gtk::Overflow::Hidden);

            self.obj()
                .connect_notify_local(Some("scale-factor"), move |picture, _| {
                    picture.queue_draw();
                });

            self.obj()
                .upcast_ref::<gtk::Accessible>()
                .update_property(&[gtk::accessible::Property::Label("Cover image")]);
        }

        fn properties() -> &'static [ParamSpec] {
            static PROPERTIES: OnceLock<Vec<ParamSpec>> = OnceLock::new();
            PROPERTIES
                .get_or_init(|| {
                    vec![
                        ParamSpecObject::builder::<gdk::Texture>("cover").build(),
                        ParamSpecEnum::builder::<CoverSize>("cover-size").build(),
                    ]
                })
                .as_ref()
        }

        fn property(&self, _id: usize, pspec: &ParamSpec) -> Value {
            match pspec.name() {
                "cover" => self.cover.borrow().to_value(),
                "cover-size" => self.cover_size.get().to_value(),
                _ => unimplemented!(),
            }
        }

        fn set_property(&self, _id: usize, value: &Value, pspec: &ParamSpec) {
            match pspec.name() {
                "cover" => self
                    .obj()
                    .set_cover(value.get::<gdk::Texture>().ok().as_ref()),
                "cover-size" => self
                    .obj()
                    .set_cover_size(value.get::<CoverSize>().unwrap_or_default()),
                _ => unimplemented!(),
            }
        }
    }

    impl WidgetImpl for CoverPicture {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::ConstantSize
        }

        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            match self.cover_size.get() {
                CoverSize::Large => (LARGE_SIZE, LARGE_SIZE, -1, -1),
                CoverSize::Small => (SMALL_SIZE, SMALL_SIZE, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if let Some(ref cover) = *self.cover.borrow() {
                let widget = self.obj();
                let scale_factor = widget.scale_factor() as f64;
                let width = widget.width() as f64 * scale_factor;
                let height = widget.height() as f64 * scale_factor;
                let ratio = cover.intrinsic_aspect_ratio();
                let (w, h) = if ratio > 1.0 {
                    (width, width / ratio)
                } else {
                    (height * ratio, height)
                };

                let x = (width - w.ceil()) / 2.0;
                let y = (height - h).floor() / 2.0;

                snapshot.save();
                snapshot.scale(1.0 / scale_factor as f32, 1.0 / scale_factor as f32);
                snapshot.translate(&graphene::Point::new(x as f32, y as f32));
                snapshot.append_scaled_texture(
                    cover,
                    gsk::ScalingFilter::Trilinear,
                    &graphene::Rect::new(0.0, 0.0, w as f32, h as f32),
                );
                snapshot.restore();
            }
        }
    }
}

glib::wrapper! {
    pub struct CoverPicture(ObjectSubclass<imp::CoverPicture>)
        @extends gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible,
                    gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for CoverPicture {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl CoverPicture {
    pub fn new(size: CoverSize) -> Self {
        let p = Self::default();
        p.set_cover_size(size);
        p
    }

    pub fn set_cover(&self, cover: Option<&gdk::Texture>) {
        if let Some(cover) = cover {
            self.imp().cover.replace(Some(cover.clone()));
        } else {
            self.imp().cover.replace(None);
        }
        self.queue_draw();
    }

    pub fn set_cover_size(&self, cover_size: CoverSize) {
        self.imp().cover_size.replace(cover_size);
        self.queue_resize();
    }
}

/// Extracts embedded cover art bytes from a local audio file via `lofty`,
/// or fetches remote cover art bytes over HTTP(S) if `art_uri` is a URL.
pub async fn fetch_cover_bytes(
    content_uri: Option<String>,
    art_uri: Option<String>,
) -> Option<Vec<u8>> {
    // 1. Try remote artwork URL first if present (YouTube Music / Apple Music)
    if let Some(url) = art_uri.as_deref() {
        if url.starts_with("http://") || url.starts_with("https://") {
            if let Ok(resp) = reqwest::get(url).await {
                if let Ok(bytes) = resp.bytes().await {
                    if !bytes.is_empty() {
                        return Some(bytes.to_vec());
                    }
                }
            }
        } else if Path::new(url).exists() {
            if let Ok(bytes) = tokio::fs::read(url).await {
                if !bytes.is_empty() {
                    return Some(bytes);
                }
            }
        }
    }

    // 2. Try embedded cover art from local audio file
    if let Some(uri) = content_uri {
        let path_str = uri.strip_prefix("file://").unwrap_or(&uri).to_string();
        if Path::new(&path_str).exists() {
            if let Ok(Ok(tagged)) =
                tokio::task::spawn_blocking(move || lofty::read_from_path(&path_str)).await
            {
                if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
                    if let Some(pic) = tag.pictures().first() {
                        return Some(pic.data().to_vec());
                    }
                }
            }
        }
    }

    None
}

/// Extracts up to 3 dominant palette RGB triples from a decoded `gdk::Texture` using `color-thief`,
/// matching upstream Amberol's dynamic window recoloring.
pub fn extract_amberol_palette(texture: &gdk::Texture) -> Option<[(u8, u8, u8); 3]> {
    let width = texture.width().max(1) as usize;
    let height = texture.height().max(1) as usize;
    let stride = width * 4;
    let mut buf = vec![0u8; stride * height];
    texture.download(&mut buf, stride);

    // GdkTexture::download writes B8G8R8A8 on little-endian
    let palette = get_palette(&buf, ColorFormat::Bgra, 10, 4).ok()?;
    if palette.is_empty() {
        return None;
    }
    let c0 = palette[0];
    let c1 = *palette.get(1).unwrap_or(&c0);
    let c2 = *palette.get(2).unwrap_or(&c1);
    Some([(c0.r, c0.g, c0.b), (c1.r, c1.g, c1.b), (c2.r, c2.g, c2.b)])
}

/// Generates the dynamic Amberol CSS variables for `.main-window`.
pub fn amberol_recolor_css(colors: [(u8, u8, u8); 3]) -> String {
    let [(r0, g0, b0), (r1, g1, b1), (r2, g2, b2)] = colors;
    format!(
        ".main-window {{\n  --background-color-0: rgb({r0} {g0} {b0});\n  --background-color-1: rgb({r1} {g1} {b1});\n  --background-color-2: rgb({r2} {g2} {b2});\n}}\n"
    )
}
