use crate::audio::CadenceAudioEngine;
use crate::state::AppController;
use cadence_dsp::GRAPHIC_LABELS;
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;

pub fn build_dsp_panel(
    controller: AppController,
    audio: Option<CadenceAudioEngine>,
    toast_overlay: adw::ToastOverlay,
) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();

    let clamp = adw::Clamp::builder()
        .maximum_size(640)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(16)
        .margin_end(16)
        .build();

    let vbox = gtk::Box::new(Orientation::Vertical, 16);
    let cfg = controller.dsp_config.read().map(|c| c.clone()).unwrap_or_default();

    // Master & Signal Path group
    let master_group = adw::PreferencesGroup::builder()
        .title("Audio effects & signal path")
        .description("64-bit floating-point RBJ biquads, ISO 226 loudness, BS2B crossfeed & AutoEQ")
        .build();

    let enabled_row = adw::SwitchRow::builder()
        .title("Enable DSP engine")
        .subtitle("Zero-touch pass-through when disabled")
        .active(cfg.enabled)
        .build();
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        enabled_row.connect_active_notify(move |r| {
            let active = r.is_active();
            let updated = ctrl.update_dsp(|c| c.enabled = active);
            if let Some(a) = &eng {
                a.set_dsp_config(&updated);
            }
        });
    }
    master_group.add(&enabled_row);

    let usb_bypass_row = adw::SwitchRow::builder()
        .title("Bypass on Bit-Perfect USB DAC")
        .subtitle("Automatically disables DSP when exclusive USB DAC output is active")
        .active(cfg.bypass_on_bit_perfect_usb)
        .build();
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        usb_bypass_row.connect_active_notify(move |r| {
            let active = r.is_active();
            let updated = ctrl.update_dsp(|c| c.bypass_on_bit_perfect_usb = active);
            if let Some(a) = &eng {
                a.set_dsp_config(&updated);
            }
        });
    }
    master_group.add(&usb_bypass_row);

    let auto_preamp_row = adw::SwitchRow::builder()
        .title("Auto Preamp & Soft Limiter")
        .subtitle(&format!(
            "Prevents digital clipping ({:+.1} dB effective headroom)",
            cfg.effective_preamp_db()
        ))
        .active(cfg.auto_preamp_enabled)
        .build();
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        auto_preamp_row.connect_active_notify(move |r| {
            let active = r.is_active();
            let updated = ctrl.update_dsp(|c| {
                c.auto_preamp_enabled = active;
                c.limiter_enabled = active;
            });
            r.set_subtitle(&format!(
                "Prevents digital clipping ({:+.1} dB effective headroom)",
                updated.effective_preamp_db()
            ));
            if let Some(a) = &eng {
                a.set_dsp_config(&updated);
            }
        });
    }
    master_group.add(&auto_preamp_row);
    vbox.append(&master_group);

    // Tone & Spatial group
    let tone_group = adw::PreferencesGroup::builder()
        .title("Tone & spatial imaging")
        .build();

    let bass_scale = make_slider_row(
        "Bass Shelf (95 Hz)",
        -12.0,
        12.0,
        cfg.bass_db as f64,
        "dB",
        {
            let ctrl = controller.clone();
            let eng = audio.clone();
            move |v| {
                let updated = ctrl.update_dsp(|c| c.bass_db = v as f32);
                if let Some(a) = &eng {
                    a.set_dsp_config(&updated);
                }
            }
        },
    );
    tone_group.add(&bass_scale);

    let treble_scale = make_slider_row(
        "Treble Shelf (8 kHz)",
        -12.0,
        12.0,
        cfg.treble_db as f64,
        "dB",
        {
            let ctrl = controller.clone();
            let eng = audio.clone();
            move |v| {
                let updated = ctrl.update_dsp(|c| c.treble_db = v as f32);
                if let Some(a) = &eng {
                    a.set_dsp_config(&updated);
                }
            }
        },
    );
    tone_group.add(&treble_scale);

    let clarity_row = adw::SwitchRow::builder()
        .title("Clarity & air")
        .subtitle("Enhances vocal presence and micro-dynamics")
        .active(cfg.clarity_enabled)
        .build();
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        clarity_row.connect_active_notify(move |r| {
            let active = r.is_active();
            let updated = ctrl.update_dsp(|c| c.clarity_enabled = active);
            if let Some(a) = &eng {
                a.set_dsp_config(&updated);
            }
        });
    }
    tone_group.add(&clarity_row);

    let crossfeed_row = adw::SwitchRow::builder()
        .title("BS2B Stereo Crossfeed")
        .subtitle("Blends left and right channels at 700 Hz for natural headphone staging")
        .active(cfg.crossfeed_enabled)
        .build();
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        crossfeed_row.connect_active_notify(move |r| {
            let active = r.is_active();
            let updated = ctrl.update_dsp(|c| c.crossfeed_enabled = active);
            if let Some(a) = &eng {
                a.set_dsp_config(&updated);
            }
        });
    }
    tone_group.add(&crossfeed_row);

    let iso_row = adw::SwitchRow::builder()
        .title("ISO 226 Equal Loudness")
        .subtitle("Balances bass and treble at lower listening volumes")
        .active(cfg.equal_loudness_enabled)
        .build();
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        iso_row.connect_active_notify(move |r| {
            let active = r.is_active();
            let updated = ctrl.update_dsp(|c| c.equal_loudness_enabled = active);
            if let Some(a) = &eng {
                a.set_dsp_config(&updated);
            }
        });
    }
    tone_group.add(&iso_row);

    let sing_row = make_slider_row(
        "Sing vocal reduction",
        0.0,
        100.0,
        (cfg.vocal_reduction_amount * 100.0) as f64,
        "%",
        {
            let ctrl = controller.clone();
            let eng = audio.clone();
            move |v| {
                let updated = ctrl.update_dsp(|c| c.vocal_reduction_amount = (v / 100.0) as f32);
                if let Some(a) = &eng {
                    a.set_dsp_config(&updated);
                }
            }
        },
    );
    tone_group.add(&sing_row);
    vbox.append(&tone_group);

    // 9-Band Graphic EQ
    let geq_group = adw::PreferencesGroup::builder()
        .title("9-Band Graphic EQ (63 Hz – 16 kHz)")
        .build();
    let geq_box = gtk::Box::new(Orientation::Horizontal, 6);
    geq_box.set_homogeneous(true);
    geq_box.set_margin_top(8);
    geq_box.set_margin_bottom(8);

    for (idx, label) in GRAPHIC_LABELS.iter().enumerate() {
        let col = gtk::Box::new(Orientation::Vertical, 4);
        let val = cfg.graphic_bands_db.get(idx).copied().unwrap_or(0.0) as f64;
        let slider = gtk::Scale::with_range(Orientation::Vertical, -12.0, 12.0, 0.5);
        slider.set_inverted(true);
        slider.set_value(val);
        slider.set_size_request(-1, 130);
        {
            let ctrl = controller.clone();
            let eng = audio.clone();
            slider.connect_value_changed(move |s| {
                let v = s.value() as f32;
                let updated = ctrl.update_dsp(|c| {
                    if c.graphic_bands_db.len() <= idx {
                        c.graphic_bands_db.resize(9, 0.0);
                    }
                    c.graphic_bands_db[idx] = v;
                });
                if let Some(a) = &eng {
                    a.set_dsp_config(&updated);
                }
            });
        }
        let lbl = gtk::Label::new(Some(label));
        lbl.add_css_class("caption");
        lbl.add_css_class("dim-label");
        col.append(&slider);
        col.append(&lbl);
        geq_box.append(&col);
    }
    geq_group.add(&geq_box);
    vbox.append(&geq_group);

    // AutoEQ / Squiglink PEQ Import
    let peq_group = adw::PreferencesGroup::builder()
        .title("AutoEQ / Squiglink Parametric EQ")
        .build();
    let peq_row = adw::ActionRow::builder()
        .title(
            cfg.peq_profile_name
                .as_deref()
                .unwrap_or("No AutoEQ profile loaded"),
        )
        .subtitle(&format!("{} active parametric bands", cfg.active_peq_count()))
        .build();

    let import_btn = gtk::Button::with_label("Import .txt");
    import_btn.set_valign(gtk::Align::Center);
    {
        let ctrl = controller.clone();
        let eng = audio.clone();
        let row_ref = peq_row.clone();
        let toasts = toast_overlay.clone();
        import_btn.connect_clicked(move |btn| {
            let dialog = gtk::FileDialog::builder()
                .title("Import AutoEQ / EqualizerAPO Profile")
                .build();
            let ctrl_c = ctrl.clone();
            let eng_c = eng.clone();
            let row_c = row_ref.clone();
            let toasts_c = toasts.clone();
            let root_win = btn.root().and_then(|r| r.downcast::<gtk::Window>().ok());
            dialog.open(root_win.as_ref(), gio::Cancellable::NONE, move |res| {
                if let Ok(file) = res {
                    if let Some(path) = file.path() {
                        if let Ok(raw) = std::fs::read_to_string(&path) {
                            let fallback = path
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or("Imported AutoEQ");
                            match ctrl_c.import_autoeq_text(&raw, fallback) {
                                Ok(name) => {
                                    let cfg = ctrl_c.dsp_config.read().unwrap().clone();
                                    row_c.set_title(&name);
                                    row_c.set_subtitle(&format!("{} active parametric bands", cfg.active_peq_count()));
                                    if let Some(a) = &eng_c {
                                        a.set_dsp_config(&cfg);
                                    }
                                    toasts_c.add_toast(adw::Toast::new(&format!("Loaded AutoEQ: {name}")));
                                }
                                Err(err) => {
                                    toasts_c.add_toast(adw::Toast::new(&err));
                                }
                            }
                        }
                    }
                }
            });
        });
    }
    peq_row.add_suffix(&import_btn);
    peq_group.add(&peq_row);
    vbox.append(&peq_group);

    clamp.set_child(Some(&vbox));
    scroller.set_child(Some(&clamp));
    scroller
}

fn make_slider_row(
    title: &str,
    min: f64,
    max: f64,
    initial: f64,
    unit: &'static str,
    on_change: impl Fn(f64) + 'static,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(&format!("{initial:+.1} {unit}"))
        .build();
    let scale = gtk::Scale::with_range(Orientation::Horizontal, min, max, 0.5);
    scale.set_value(initial);
    scale.set_size_request(180, -1);
    scale.set_valign(gtk::Align::Center);
    let row_c = row.clone();
    scale.connect_value_changed(move |s| {
        let v = s.value();
        row_c.set_subtitle(&format!("{v:+.1} {unit}"));
        on_change(v);
    });
    row.add_suffix(&scale);
    row
}
