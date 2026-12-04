//! The WebView2 runtime, when Windows does not have it.
//!
//! The window is a WebView2 page, so without the runtime nothing can be shown. Windows 10
//! and 11 normally carry it; some PCs (LTSC editions, stripped images, machines where it
//! was removed) do not. The offline packages ship Microsoft's standalone runtime installer
//! next to the executable, and this module offers it before the window is created:
//!
//! - the runtime is detected the way Microsoft documents it, by the `pv` value of the
//!   runtime's EdgeUpdate client key, per machine or per user;
//! - when it is missing and `MicrosoftEdgeWebView2RuntimeInstallerX64.exe` sits beside the
//!   executable, a native message box asks before running it, and waits for it;
//! - in every other case, including "No" and a failed install, the application starts as
//!   it always has. This never stops a launch that would otherwise have worked.
//!
//! Nothing here touches the network: the installer is the offline one.

use std::path::{Path, PathBuf};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_YESNO,
};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

/// The file name Microsoft gives the x64 standalone (offline) installer.
pub const INSTALLER: &str = "MicrosoftEdgeWebView2RuntimeInstallerX64.exe";

/// The WebView2 runtime's client id under EdgeUpdate.
const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

/// A `pv` value that names a real version. Microsoft documents empty and 0.0.0.0 as
/// "not installed".
pub fn is_version(pv: &str) -> bool {
    let pv = pv.trim();
    !pv.is_empty() && pv != "0.0.0.0"
}

/// Whether the Evergreen runtime is installed, per machine (either registry view) or for
/// this user.
pub fn installed() -> bool {
    let keys = [
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\WOW6432Node\{CLIENT}")),
        (HKEY_LOCAL_MACHINE, format!(r"SOFTWARE\{CLIENT}")),
        (HKEY_CURRENT_USER, format!(r"Software\{CLIENT}")),
    ];
    keys.iter().any(|(root, path)| {
        RegKey::predef(*root)
            .open_subkey(path)
            .and_then(|k| k.get_value::<String, _>("pv"))
            .is_ok_and(|pv| is_version(&pv))
    })
}

/// The bundled installer, when this copy was shipped with one.
fn bundled_installer() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.parent()?.join(INSTALLER);
    path.is_file().then_some(path)
}

fn italian() -> bool {
    // The primary language id of the Windows display language; 0x10 is Italian.
    unsafe { GetUserDefaultUILanguage() & 0x3ff == 0x10 }
}

fn message(text: &str, caption: &str, style: u32) -> i32 {
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (text, caption) = (wide(text), wide(caption));
    unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), style) }
}

fn run_installer(path: &Path) -> bool {
    std::process::Command::new(path)
        .arg("/install")
        .status()
        .is_ok_and(|s| s.success())
}

/// Offer the bundled runtime installer when the runtime is missing. Returns once the
/// application can try to start, whatever the answer was.
pub fn ensure() {
    if installed() {
        return;
    }
    let Some(installer) = bundled_installer() else {
        return;
    };
    let it = italian();
    let caption = "OST/PST Studio";
    let ask = if it {
        "Su questo PC manca Microsoft Edge WebView2 Runtime, il componente di Windows che \
         serve a mostrare la finestra di OST/PST Studio.\n\nQuesta copia include \
         l'installer offline ufficiale di Microsoft. Installarlo ora? Non serve una \
         connessione a internet."
    } else {
        "This PC is missing the Microsoft Edge WebView2 Runtime, the Windows component \
         OST/PST Studio needs to show its window.\n\nThis copy includes Microsoft's \
         official offline installer. Install it now? No internet connection is needed."
    };
    if message(ask, caption, MB_YESNO | MB_ICONINFORMATION) != IDYES {
        return;
    }
    if !run_installer(&installer) || !installed() {
        let failed = if it {
            "L'installazione di WebView2 non è stata completata. OST/PST Studio prova \
             comunque ad avviarsi; se la finestra non si apre, esegui a mano \
             MicrosoftEdgeWebView2RuntimeInstallerX64.exe dalla cartella del programma."
        } else {
            "The WebView2 installation did not complete. OST/PST Studio will try to start \
             anyway; if the window does not open, run \
             MicrosoftEdgeWebView2RuntimeInstallerX64.exe from the program's folder."
        };
        message(failed, caption, MB_OK | MB_ICONWARNING);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_value_means_installed_and_the_documented_blanks_do_not() {
        assert!(is_version("131.0.2903.70"));
        assert!(!is_version(""));
        assert!(!is_version("  "));
        assert!(!is_version("0.0.0.0"));
    }

    /// The CI runners have the runtime, so detection must find it there. A false "missing"
    /// would offer an install to everyone.
    #[test]
    fn the_runtime_on_this_machine_is_detected() {
        if std::env::var_os("CI").is_none() {
            eprintln!("skipping: only meaningful on a CI runner with WebView2");
            return;
        }
        assert!(installed());
    }
}
