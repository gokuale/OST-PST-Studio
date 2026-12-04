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
//!   executable with a valid Authenticode signature from Microsoft Corporation, a native
//!   message box asks before running it, and waits for it. A file of that name that is not
//!   Microsoft's is never offered or run;
//! - in every other case, including "No" and a failed install, the application starts as
//!   it always has. This never stops a launch that would otherwise have worked.
//!
//! Nothing here touches the network: the installer is the offline one.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_YESNO,
};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use winreg::RegKey;

/// The file name Microsoft gives the x64 standalone (offline) installer.
pub const INSTALLER: &str = "MicrosoftEdgeWebView2RuntimeInstallerX64.exe";

/// Keeps the signature check from flashing a console window.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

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
        (
            HKEY_LOCAL_MACHINE,
            format!(r"SOFTWARE\WOW6432Node\{CLIENT}"),
        ),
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

/// Whether `path` carries a valid Authenticode signature whose signer is Microsoft
/// Corporation. Asked of Windows' own `Get-AuthenticodeSignature`, from System32 by full
/// path, with the file passed through the environment rather than the command line.
/// Anything other than a clear yes is a no.
fn signed_by_microsoft(path: &Path) -> bool {
    let Some(root) = std::env::var_os("SystemRoot") else {
        return false;
    };
    let shell = PathBuf::from(root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let script = "$s = Get-AuthenticodeSignature -LiteralPath $env:OSTPST_WEBVIEW2_INSTALLER; \
                  \"$($s.Status)|$($s.SignerCertificate.Subject)\"";
    let Ok(out) = std::process::Command::new(shell)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("OSTPST_WEBVIEW2_INSTALLER", path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return false;
    };
    signature_is_microsofts(&String::from_utf8_lossy(&out.stdout))
}

/// `Status|Subject` as printed by the check above.
pub fn signature_is_microsofts(line: &str) -> bool {
    let Some((status, subject)) = line.trim().split_once('|') else {
        return false;
    };
    status == "Valid"
        && subject
            .split(", ")
            .any(|part| part == "O=Microsoft Corporation")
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
    if !signed_by_microsoft(&installer) {
        return;
    }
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

    #[test]
    fn only_a_valid_microsoft_signature_passes() {
        let ms = "Valid|CN=Microsoft Corporation, O=Microsoft Corporation, L=Redmond, S=Washington, C=US";
        assert!(signature_is_microsofts(ms));
        assert!(signature_is_microsofts(&format!("{ms}\r\n")));
        assert!(!signature_is_microsofts(
            &ms.replace("Valid", "HashMismatch")
        ));
        assert!(!signature_is_microsofts("NotSigned|"));
        assert!(!signature_is_microsofts(
            "Valid|CN=Evil, O=Microsoft Corporation Fake, C=US"
        ));
        assert!(!signature_is_microsofts(
            "Valid|CN=Microsoft Corporation, O=Evil Ltd"
        ));
        assert!(!signature_is_microsofts(""));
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
