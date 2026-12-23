//! Desktop Open / Save windows: the platform's own file dialogs through
//! `rfd` (Windows and macOS natively; Linux through the XDG desktop portal,
//! or zenity where there is no portal). Where no dialog can appear, for
//! example on a bare X server, the app keeps its own path prompt.
//!
//! The browser build has no paths: it uploads and downloads instead
//! ([`crate::web_file`]).

use std::path::{Path, PathBuf};

/// Extensions of a CircuitCraft design.
pub const DESIGN_EXT: [&str; 1] = ["json"];
/// Extensions read and written as SPICE netlists (as `document.open` and
/// `document.save` do).
pub const SPICE_EXT: [&str; 6] = ["cir", "sp", "spi", "spice", "net", "ckt"];

/// Translated window titles and filter names.
pub struct Names<'a> {
    pub open_title: &'a str,
    pub save_title: &'a str,
    pub design: &'a str,
    pub spice: &'a str,
    pub all: &'a str,
}

/// Whether a platform file dialog can appear in this session.
pub fn available() -> bool {
    let dbus = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    available_on(std::env::consts::OS, dbus.as_deref(), on_path("zenity"))
}

/// Windows and macOS always have one; other systems need a D-Bus session
/// (for the desktop portal) or zenity.
fn available_on(os: &str, dbus: Option<&str>, zenity: bool) -> bool {
    match os {
        "windows" | "macos" => true,
        _ => dbus.is_some_and(|d| !d.trim().is_empty()) || zenity,
    }
}

fn on_path(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|d| d.join(program).is_file()))
}

/// The Open window. `None`: the user cancelled.
pub fn open(names: &Names<'_>, start: Option<&Path>) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new()
        .set_title(names.open_title)
        .add_filter(names.design, &DESIGN_EXT)
        .add_filter(names.spice, &SPICE_EXT)
        .add_filter(names.all, &["*"]);
    if let Some(dir) = start {
        d = d.set_directory(dir);
    }
    d.pick_file()
}

/// An Open window for one kind of file (`exts`) besides all files.
pub fn open_with(
    title: &str,
    filter: &str,
    exts: &[&str],
    all: &str,
    start: Option<&Path>,
) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new()
        .set_title(title)
        .add_filter(filter, exts)
        .add_filter(all, &["*"]);
    if let Some(dir) = start {
        d = d.set_directory(dir);
    }
    d.pick_file()
}

/// The Save window, offering `file_name`. `None`: the user cancelled.
pub fn save(names: &Names<'_>, start: Option<&Path>, file_name: &str) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new()
        .set_title(names.save_title)
        .add_filter(names.design, &DESIGN_EXT)
        .add_filter(names.spice, &SPICE_EXT)
        .set_file_name(file_name);
    if let Some(dir) = start {
        d = d.set_directory(dir);
    }
    d.save_file().map(with_default_extension)
}

/// A name chosen without an extension is saved as a design (`.json`).
/// Save window for an export (PDF, CSV): one filter, and `ext` added to a
/// name typed without an extension.
pub fn save_export(
    title: &str,
    filter: &str,
    ext: &str,
    start: Option<&Path>,
    file_name: &str,
) -> Option<PathBuf> {
    let mut d = rfd::FileDialog::new()
        .set_title(title)
        .add_filter(filter, &[ext])
        .set_file_name(file_name);
    if let Some(dir) = start {
        d = d.set_directory(dir);
    }
    d.save_file().map(|p| {
        if p.extension().is_none() {
            p.with_extension(ext)
        } else {
            p
        }
    })
}

/// Export file name next to the design: `rc.json` gives `rc.pdf`.
pub fn export_name(last: &str, ext: &str) -> String {
    let name = file_name(last);
    let stem = Path::new(&name)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("devre");
    format!("{stem}.{ext}")
}

/// Opens `path` in the system's default viewer (the PDF viewer, which
/// prints). Returns the error text when no viewer could be started.
pub fn open_in_viewer(path: &Path) -> Result<(), String> {
    let mut cmd = match std::env::consts::OS {
        "windows" => {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "start", ""]);
            c
        }
        "macos" => std::process::Command::new("open"),
        _ => std::process::Command::new("xdg-open"),
    };
    cmd.arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Where Print writes its PDF: the temporary folder, named after the
/// design (letters, digits, `-` and `_` only).
pub fn print_path(title: &str) -> PathBuf {
    let stem: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(60)
        .collect();
    let stem = stem.trim_matches('_');
    let stem = if stem.is_empty() { "devre" } else { stem };
    std::env::temp_dir().join(format!("circuitcraft-{stem}.pdf"))
}

pub fn with_default_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_none() {
        path.with_extension("json")
    } else {
        path
    }
}

/// The folder to start in: the last path's folder (or the path itself),
/// when it is an existing absolute folder.
pub fn start_dir(last: &str) -> Option<PathBuf> {
    let p = Path::new(last.trim());
    let dir = if p.is_dir() { p } else { p.parent()? };
    (dir.is_absolute() && dir.is_dir()).then(|| dir.to_path_buf())
}

/// The file name the Save window offers: the last path's, else `devre.json`.
pub fn file_name(last: &str) -> String {
    Path::new(last.trim())
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .unwrap_or("devre.json")
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialogs_need_a_portal_or_zenity_outside_windows_and_macos() {
        assert!(available_on("windows", None, false));
        assert!(available_on("macos", None, false));
        assert!(!available_on("linux", None, false));
        assert!(!available_on("linux", Some("  "), false));
        assert!(available_on(
            "linux",
            Some("unix:path=/run/user/1000/bus"),
            false
        ));
        assert!(available_on("freebsd", None, true));
    }

    #[test]
    fn save_names_default_to_a_design_in_the_last_folder() {
        assert_eq!(
            with_default_extension(PathBuf::from("/tmp/amp")),
            PathBuf::from("/tmp/amp.json")
        );
        assert_eq!(
            with_default_extension(PathBuf::from("/tmp/amp.cir")),
            PathBuf::from("/tmp/amp.cir")
        );
        assert_eq!(file_name("/home/u/lab/rc.json"), "rc.json");
        assert_eq!(export_name("/home/u/lab/rc.json", "pdf"), "rc.pdf");
        assert_eq!(export_name("", "csv"), "devre.csv");
        let p = print_path("Bölücü / test: 1");
        assert_eq!(
            p.file_name().and_then(|n| n.to_str()),
            Some("circuitcraft-B_l_c____test__1.pdf")
        );
        assert!(print_path("??").ends_with("circuitcraft-devre.pdf"));
        assert_eq!(file_name(""), "devre.json");
        let dir = std::env::temp_dir();
        let inside = dir.join("circuitcraft-none.json");
        assert_eq!(start_dir(&inside.to_string_lossy()), Some(dir.clone()));
        assert_eq!(start_dir(&dir.to_string_lossy()), Some(dir));
        assert_eq!(start_dir("devre.json"), None);
        assert_eq!(start_dir("/no/such/folder/x.json"), None);
    }
}
