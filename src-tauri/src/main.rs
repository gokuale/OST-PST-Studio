// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Before the window: a PC without the WebView2 runtime can install it from the
    // offline installer shipped beside this executable.
    #[cfg(windows)]
    ostpst_studio_lib::webview2::ensure();
    ostpst_studio_lib::run()
}
