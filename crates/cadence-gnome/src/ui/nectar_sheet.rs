use crate::state::AppController;
use gtk4::prelude::*;
use gtk4::{self as gtk, Orientation};
use libadwaita as adw;
use libadwaita::prelude::*;

pub fn build_nectar_panel(
    controller: AppController,
    toast_overlay: adw::ToastOverlay,
) -> gtk::ScrolledWindow {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .build();

    let clamp = adw::Clamp::builder()
        .maximum_size(600)
        .margin_top(12)
        .margin_bottom(24)
        .margin_start(16)
        .margin_end(16)
        .build();

    let vbox = gtk::Box::new(Orientation::Vertical, 16);

    let st = controller.nectar_state.read().map(|s| s.clone()).unwrap_or_default();
    let this_group = adw::PreferencesGroup::builder()
        .title("NectarCast v2 Continuity")
        .description("QUIC + mutual Ed25519 TLS 1.3 with pure-Rust mDNS (_nectarcast._udp.local.)")
        .build();

    let quic_sub = if !st.v2_quic_endpoint.is_empty() {
        format!(
            "QUIC {} · TCP {} · ID {}",
            st.v2_quic_endpoint,
            if st.local_endpoint.is_empty() { "off" } else { &st.local_endpoint },
            &st.v2_device_id[..st.v2_device_id.len().min(12)]
        )
    } else if !st.local_endpoint.is_empty() {
        format!("Listening on TCP {}", st.local_endpoint)
    } else {
        "Starting NectarCast v2 node…".to_string()
    };

    let endpoint_row = adw::ActionRow::builder()
        .title(&st.device_name)
        .subtitle(&quic_sub)
        .build();
    if st.mdns_active {
        let mdns_badge = gtk::Label::new(Some("mDNS Active"));
        mdns_badge.add_css_class("cadence-badge");
        mdns_badge.set_valign(gtk::Align::Center);
        endpoint_row.add_suffix(&mdns_badge);
    }
    this_group.add(&endpoint_row);

    let manual_row = adw::EntryRow::builder()
        .title("Direct peer (host:port)")
        .show_apply_button(true)
        .build();

    let peers_group = adw::PreferencesGroup::builder()
        .title("Discovered & paired devices")
        .build();

    let peers_list = gtk::ListBox::new();
    peers_list.add_css_class("boxed-list");
    peers_list.set_selection_mode(gtk::SelectionMode::None);
    peers_group.add(&peers_list);

    let populate_peers = {
        let ctrl = controller.clone();
        let list = peers_list.clone();
        let toasts = toast_overlay.clone();
        move || {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            let peers = ctrl.nectar.peers();
            if peers.is_empty() {
                let empty = adw::ActionRow::builder()
                    .title("Scanning LAN via mDNS…")
                    .subtitle("Open Cadence on Android or another Fedora device on the same network, or add host:port above.")
                    .build();
                list.append(&empty);
                return;
            }
            for peer in peers {
                let proto_tag = if peer.protocol_version >= 2 { "v2" } else { "v1" };
                let row = adw::ActionRow::builder()
                    .title(&peer.display_name)
                    .subtitle(&format!(
                        "{} ({}) · {}:{}",
                        peer.transport_label, proto_tag, peer.host, peer.port
                    ))
                    .build();
                let cast_btn = gtk::Button::with_label("Hand off");
                cast_btn.add_css_class("suggested-action");
                cast_btn.set_valign(gtk::Align::Center);
                let ctrl_c = ctrl.clone();
                let peer_c = peer.clone();
                let toasts_c = toasts.clone();
                cast_btn.connect_clicked(move |_| {
                    let snapshot = ctrl_c.ui_state.read().ok().map(|s| {
                        (s.current_track.clone(), s.position_ms, s.is_playing, s.yt_queue.clone())
                    });
                    if let Some((Some(track), pos, playing, queue)) = snapshot {
                        let nectar = ctrl_c.nectar.clone();
                        let peer_inner = peer_c.clone();
                        let toasts_inner = toasts_c.clone();
                        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
                        ctrl_c.runtime.spawn(async move {
                            let res = nectar
                                .handoff_to_peer(&peer_inner, &track, pos, playing, &queue)
                                .await;
                            let _ = tx.send(res);
                        });
                        let peer_name = peer_c.display_name.clone();
                        glib::timeout_add_local(std::time::Duration::from_millis(80), move || {
                            match rx.try_recv() {
                                Ok(Ok(())) => {
                                    toasts_inner.add_toast(adw::Toast::new(&format!(
                                        "Handed off playback to {peer_name}"
                                    )));
                                    glib::ControlFlow::Break
                                }
                                Ok(Err(err)) => {
                                    toasts_inner.add_toast(adw::Toast::new(&err));
                                    glib::ControlFlow::Break
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => glib::ControlFlow::Continue,
                                Err(_) => glib::ControlFlow::Break,
                            }
                        });
                    } else {
                        toasts_c.add_toast(adw::Toast::new("Play a YouTube Music track first to hand off"));
                    }
                });
                row.add_suffix(&cast_btn);
                list.append(&row);
            }
        }
    };

    let refresh_btn = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh_btn.add_css_class("flat");
    refresh_btn.set_tooltip_text(Some("Refresh mDNS peers"));
    {
        let pop = populate_peers.clone();
        refresh_btn.connect_clicked(move |_| pop());
    }
    peers_group.set_header_suffix(Some(&refresh_btn));

    {
        let ctrl = controller.clone();
        let toasts = toast_overlay.clone();
        let pop = populate_peers.clone();
        manual_row.connect_apply(move |entry| {
            let text = entry.text().to_string();
            match ctrl.add_nectar_manual_peer(&text) {
                Ok(peer) => {
                    entry.set_text("");
                    pop();
                    toasts.add_toast(adw::Toast::new(&format!("Added peer {}", peer.display_name)));
                }
                Err(err) => {
                    toasts.add_toast(adw::Toast::new(&err));
                }
            }
        });
    }
    this_group.add(&manual_row);
    populate_peers();

    vbox.append(&this_group);
    vbox.append(&peers_group);
    clamp.set_child(Some(&vbox));
    scroller.set_child(Some(&clamp));
    scroller
}
