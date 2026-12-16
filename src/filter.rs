// Apps that are part of the desktop session itself, not user apps
// an agent would pilot. They are skipped during observe so they do
// not cost queries nor pollute the result. Edit this list freely.
pub const IGNORED_APPS: &[&str] = &[
    "Google Chrome",
    "mutter-x11-frames",
    "gjs",
    "ibus-extension-gtk3",
    "update-notifier",
    "evolution-alarm-notify",
    "xdg-desktop-portal-gtk",
    "xdg-desktop-portal-gnome",
    "mutter-x11-frames",
];

pub fn ignored(app_name: &str) -> bool {
    IGNORED_APPS.contains(&app_name.trim())
}
