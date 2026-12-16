// SPDX-FileCopyrightText: 2023  Yuri Izmer
// SPDX-License-Identifier: GPL-3.0-or-later

// Ported from upstream Amberol (https://gitlab.gnome.org/World/amberol)

use std::cell::{Cell, OnceCell};

use gtk4::{self as gtk, gdk, glib, graphene, gsk, prelude::*};
use libadwaita as adw;
use libadwaita::prelude::*;
use libadwaita::subclass::prelude::*;

const SPACING: f32 = 32.0;

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::Marquee)]
    pub struct Marquee {
        pub(super) child: gtk::Label,

        pub(super) rotation_progress: Cell<f32>,
        pub(super) label_fits: Cell<bool>,

        pub(super) animation: OnceCell<adw::TimedAnimation>,

        #[property(
            get = |imp: &Self| imp.child.label(),
            set = Self::set_label,
        )]
        pub(super) label: std::marker::PhantomData<glib::GString>,

        #[property(get, set = Self::set_width_chars)]
        pub(super) width_chars: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Marquee {
        const NAME: &'static str = "CadenceAmberolMarquee";
        type Type = super::Marquee;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("label");
            klass.set_accessible_role(gtk::AccessibleRole::Label);
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for Marquee {
        fn constructed(&self) {
            self.parent_constructed();

            let widget = self.obj().clone();

            self.child.set_parent(&widget);
            self.child.set_xalign(0.5);

            let target = {
                let w_weak = widget.downgrade();
                adw::CallbackAnimationTarget::new(move |value| {
                    if let Some(w) = w_weak.upgrade() {
                        w.imp().set_rotation_progress(value as f32);
                    }
                })
            };

            let animation = adw::TimedAnimation::builder()
                .widget(&widget)
                .value_from(0.0)
                .value_to(1.0)
                .target(&target)
                .easing(adw::Easing::EaseInOutCubic)
                .build();

            {
                let w_weak = widget.downgrade();
                animation.connect_done(move |_| {
                    let w_weak2 = w_weak.clone();
                    glib::timeout_add_local_once(
                        std::time::Duration::from_millis(1500),
                        move || {
                            if let Some(w) = w_weak2.upgrade() {
                                let imp = w.imp();
                                if !imp.label_fits.get() {
                                    if let Some(anim) = imp.animation.get() {
                                        if anim.state() != adw::AnimationState::Playing {
                                            anim.play();
                                        }
                                    }
                                }
                            }
                        },
                    );
                });
            }

            let _ = self.animation.set(animation);
        }

        fn dispose(&self) {
            self.child.unparent();
        }
    }

    impl WidgetImpl for Marquee {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                (0, self.width_pixels(), -1, -1)
            } else {
                self.child.measure(orientation, for_size)
            }
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let (_min, natural) = self.child.preferred_size();
            let child_width = natural.width().max(width);
            self.child.allocate(child_width, natural.height(), -1, None);

            if let Some(animation) = self.animation.get() {
                animation.set_duration(child_width.max(20) as u32 * 30);
            }

            if self.child.width() > width {
                self.label_fits.set(false);
                self.start_animation();
            } else {
                self.label_fits.set(true);
                self.stop_animation();
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if self.label_fits.get() {
                self.parent_snapshot(snapshot);
                return;
            }

            let widget = self.obj();
            let width = widget.width() as f32;
            let node = {
                let s = gtk::Snapshot::new();
                self.parent_snapshot(&s);
                s.to_node()
            };

            let Some(node) = node else {
                return;
            };

            let label_bounds = node.bounds();
            let label_width = label_bounds.width();
            let label_height = label_bounds.height();
            let gradient_width = SPACING * 0.5;

            let bounds = graphene::Rect::new(
                -gradient_width,
                label_bounds.y(),
                width + gradient_width,
                label_height,
            );

            snapshot.push_mask(gsk::MaskMode::InvertedAlpha);
            {
                let l_start = bounds.top_left();
                let mut l_end = bounds.top_left();
                l_end.set_x(l_end.x() + gradient_width);

                snapshot.append_linear_gradient(
                    &bounds,
                    &l_start,
                    &l_end,
                    &[
                        gsk::ColorStop::new(0.0, gdk::RGBA::BLACK),
                        gsk::ColorStop::new(1.0, gdk::RGBA::TRANSPARENT),
                    ],
                );

                let mut r_start = bounds.top_right();
                r_start.set_x(r_start.x() - gradient_width);
                let r_end = bounds.top_right();

                snapshot.append_linear_gradient(
                    &bounds,
                    &r_start,
                    &r_end,
                    &[
                        gsk::ColorStop::new(0.0, gdk::RGBA::TRANSPARENT),
                        gsk::ColorStop::new(1.0, gdk::RGBA::BLACK),
                    ],
                );
            }
            snapshot.pop();

            snapshot.push_clip(&bounds);
            snapshot.translate(&graphene::Point::new(
                -(label_width + SPACING) * self.rotation_progress.get(),
                0.0,
            ));

            snapshot.append_node(&node);
            snapshot.translate(&graphene::Point::new(label_width + SPACING, 0.0));
            snapshot.append_node(&node);

            snapshot.pop();
            snapshot.pop();
        }
    }

    impl Marquee {
        fn set_label(&self, value: Option<glib::GString>) {
            if let Some(value) = value {
                self.child.set_label(&value);
            } else {
                self.child.set_label("");
            }

            if let Some(animation) = self.animation.get() {
                if animation.state() == adw::AnimationState::Playing {
                    animation.skip();
                }
            }
        }

        fn set_rotation_progress(&self, value: f32) {
            self.rotation_progress.replace(value.rem_euclid(1.0));
            self.obj().queue_draw();
        }

        fn set_width_chars(&self, value: i32) {
            if self.width_chars.replace(value) != value {
                self.obj().queue_resize();
            }
        }

        fn width_pixels(&self) -> i32 {
            let metrics = self.obj().pango_context().metrics(None, None);
            let char_width = metrics
                .approximate_char_width()
                .max(metrics.approximate_digit_width());
            let width = char_width * self.width_chars.get();
            width / gtk::pango::SCALE
        }

        fn start_animation(&self) {
            if let Some(animation) = self.animation.get() {
                if animation.state() != adw::AnimationState::Playing {
                    let anim_weak = animation.downgrade();
                    glib::timeout_add_local_once(
                        std::time::Duration::from_millis(1500),
                        move || {
                            if let Some(anim) = anim_weak.upgrade() {
                                if anim.state() != adw::AnimationState::Playing {
                                    anim.play();
                                }
                            }
                        },
                    );
                }
            }
        }

        fn stop_animation(&self) {
            if let Some(animation) = self.animation.get() {
                animation.pause();
            }
        }
    }
}

glib::wrapper! {
    pub struct Marquee(ObjectSubclass<imp::Marquee>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Marquee {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl Marquee {
    pub fn new(width_chars: i32) -> Self {
        let m = Self::default();
        m.set_width_chars(width_chars);
        m
    }

    pub fn set_text(&self, text: &str) {
        self.imp().child.set_label(text);
        if let Some(anim) = self.imp().animation.get() {
            if anim.state() == adw::AnimationState::Playing {
                anim.skip();
            }
        }
        self.queue_resize();
    }
}
