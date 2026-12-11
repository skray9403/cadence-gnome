mod state;

#[cfg(feature = "gnome")]
mod audio;
#[cfg(feature = "gnome")]
mod mpris;
#[cfg(feature = "gnome")]
mod ui;

#[cfg(feature = "gnome")]
fn main() -> glib::ExitCode {
    use libadwaita::prelude::*;

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "cadence_gnome=info".into()),
        )
        .init();

    gstreamer::init().expect("Failed to initialize GStreamer");

    let app = libadwaita::Application::builder()
        .application_id("io.github.cadence_music.App")
        .build();

    app.connect_activate(|app| {
        ui::window::build_ui(app);
    });

    app.run()
}

#[cfg(not(feature = "gnome"))]
fn main() {
    println!("cadence-gnome built without `gnome` feature (headless test mode).");
}
