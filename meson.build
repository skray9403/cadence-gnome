project('cadence-gnome', 'rust',
  version: '0.1.0',
  license: ['GPL-3.0-or-later'],
  meson_version: '>= 0.59.0',
)

dependency('gtk4', version: '>= 4.14')
dependency('libadwaita-1', version: '>= 1.6')
dependency('gstreamer-1.0', version: '>= 1.20')
dependency('gstreamer-plugins-base-1.0', version: '>= 1.20')

cargo = find_program('cargo', required: true)
gnome = import('gnome')

profile = get_option('profile')
cargo_options = [
  '--manifest-path', meson.project_source_root() / 'Cargo.toml',
  '--target-dir', meson.project_build_root() / 'target',
  '-p', 'cadence-gnome',
]

if profile == 'development'
  rust_target = 'debug'
else
  cargo_options += ['--release']
  rust_target = 'release'
endif

cargo_build = custom_target(
  'cadence-music',
  build_by_default: true,
  build_always_stale: true,
  output: 'cadence-music',
  console: true,
  install: true,
  install_dir: get_option('bindir'),
  command: [
    'sh', '-c',
    'out="$1"; shift; cargo build "$@" && cp "$TARGET_DIR/$RUST_TARGET/cadence-music" "$out"',
    '--',
    '@OUTPUT@',
  ] + cargo_options,
  env: {
    'CARGO_HOME': meson.project_build_root() / 'cargo-home',
    'TARGET_DIR': meson.project_build_root() / 'target',
    'RUST_TARGET': rust_target,
  },
)

install_data(
  'data/io.github.cadence_music.App.desktop',
  install_dir: get_option('datadir') / 'applications',
)

install_data(
  'data/io.github.cadence_music.App.metainfo.xml',
  install_dir: get_option('datadir') / 'metainfo',
)

install_data(
  'data/icons/hicolor/scalable/apps/io.github.cadence_music.App.svg',
  install_dir: get_option('datadir') / 'icons' / 'hicolor' / 'scalable' / 'apps',
)

gnome.post_install(
  gtk_update_icon_cache: true,
  update_desktop_database: true,
)
