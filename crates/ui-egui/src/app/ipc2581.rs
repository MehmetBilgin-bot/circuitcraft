//! File → Board file (IPC-2581)…: the whole board in one file for the
//! board house and the assembler. The file comes from
//! `pcb.export_ipc2581`; the date in it is this computer's, in UTC.

use super::{CircuitCraftApp, field};
use serde_json::{Value, json};

/// `rc.xml` → `rc-ipc2581.xml`, so it is not taken for the design.
fn file_name(xml: String) -> String {
    match xml.strip_suffix(".xml") {
        Some(stem) if !stem.ends_with("-ipc2581") => format!("{stem}-ipc2581.xml"),
        _ => xml,
    }
}

/// `YYYY-MM-DDThh:mm:ssZ` of a time in seconds since 1970 (Gregorian
/// calendar, days counted from 1 March so the leap day comes last).
fn utc(seconds: u64) -> String {
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let m = (5 * of_year + 2) / 153;
    let day = of_year - (153 * m + 2) / 5 + 1;
    let month = if m < 10 { m + 3 } else { m - 9 };
    let year = era * 400 + year_of_era + u64::from(month <= 2);
    let (h, min, s) = (rest / 3_600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{min:02}:{s:02}Z")
}

/// Seconds since 1970 by the computer's clock; 0 when it is set earlier.
fn now() -> u64 {
    #[cfg(target_arch = "wasm32")]
    let seconds = (js_sys::Date::now() / 1000.0) as u64;
    #[cfg(not(target_arch = "wasm32"))]
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    // The format has four digits for the year.
    seconds.min(253_402_300_799)
}

impl CircuitCraftApp {
    /// The platform's Save window, the path prompt, or a download on the
    /// web.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn export_ipc2581(&mut self) {
        use crate::native_file as nf;
        let name = file_name(nf::export_name(&self.file_path, "xml"));
        if !nf::available() {
            self.export_path = name;
            self.file_dialog = Some(super::FileMode::ExportIpc);
            return;
        }
        let picked = nf::save_export(
            &self.t("file.export_ipc2581"),
            &self.t("file.filter_ipc2581"),
            "xml",
            nf::start_dir(&self.file_path).as_deref(),
            &name,
        );
        if let Some(path) = picked {
            self.ipc2581_to(&path.to_string_lossy());
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn export_ipc2581(&mut self) {
        let Some(out) = self.exec("pcb.export_ipc2581", json!({ "date": utc(now()) })) else {
            return;
        };
        let name = file_name(crate::web_file::download_name_with(&self.file_path, "xml"));
        let text = field(&out, "xml").as_str().unwrap_or_default();
        match crate::web_file::download_text(&name, text, "application/xml") {
            Ok(()) => self.ipc2581_written(&name, &out),
            Err(e) => {
                let line = self.tr.tf("file.failed", &[("message", &e)]);
                self.log_line(false, line);
            }
        }
    }

    /// `pcb.export_ipc2581` to a file; returns whether it was written.
    pub(super) fn ipc2581_to(&mut self, path: &str) -> bool {
        let params = json!({ "path": path, "date": utc(now()) });
        let Some(out) = self.exec("pcb.export_ipc2581", params) else {
            return false;
        };
        self.ipc2581_written(path, &out);
        true
    }

    fn ipc2581_written(&mut self, path: &str, out: &Value) {
        let n = |k: &str| field(out, k).as_u64().unwrap_or(0).to_string();
        let text = self.tr.tf(
            "file.ipc2581_saved",
            &[
                ("path", path),
                ("parts", &n("components")),
                ("nets", &n("nets")),
                ("holes", &n("holes")),
            ],
        );
        self.log_line(true, text);
        self.fab_warnings(out);
        if field(out, "outdated").as_u64().unwrap_or(0) > 0 {
            let count = n("outdated");
            let text = self.tr.tf("file.ipc2581_outdated", &[("count", &count)]);
            self.log_line(false, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_names() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951_782_399), "2000-02-28T23:59:59Z");
        assert_eq!(utc(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(utc(1_735_689_599), "2024-12-31T23:59:59Z");
        assert_eq!(utc(1_798_104_600), "2026-12-24T09:30:00Z");
        assert_eq!(utc(253_402_300_799), "9999-12-31T23:59:59Z");
        assert!(now() > 1_700_000_000);
        assert_eq!(file_name("rc.xml".into()), "rc-ipc2581.xml");
        assert_eq!(file_name("rc-ipc2581.xml".into()), "rc-ipc2581.xml");
    }
}
