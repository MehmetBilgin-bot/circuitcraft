//! Browser download / upload of documents.
//!
//! The browser has no file paths, so the web build saves with a download
//! (`document.export` → Blob → `<a download>`) and opens with a file picker
//! (`<input type=file>` → text → `document.import`). The picked file arrives
//! asynchronously and is parked in an [`Inbox`] owned by the app instance
//! (no global state); the next frame hands it to the engine.

use std::cell::RefCell;
use std::rc::Rc;

/// A file the user picked in the browser.
#[derive(Debug, Clone, PartialEq)]
pub struct Upload {
    pub name: String,
    /// File text, or a description of why it could not be read.
    pub text: Result<String, String>,
}

/// Per-app slot for an upload that finished reading.
#[derive(Debug, Clone, Default)]
pub struct Inbox(Rc<RefCell<Option<Upload>>>);

impl Inbox {
    /// Takes the finished upload, if any.
    pub fn take(&self) -> Option<Upload> {
        self.0.try_borrow_mut().ok()?.take()
    }

    /// Stores a finished upload (replacing an unread one).
    pub fn put(&self, upload: Upload) {
        if let Ok(mut slot) = self.0.try_borrow_mut() {
            *slot = Some(upload);
        }
    }
}

/// File name offered for a download: the last component of the remembered
/// path, with a `.json` extension, or `devre.json`.
pub fn download_name(path: &str) -> String {
    download_name_with(path, "json")
}

/// [`download_name`] with another extension (`rc.json` → `rc.pdf`).
pub fn download_name_with(path: &str, ext: &str) -> String {
    let base = path
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(100)
        .collect::<String>();
    let lower = base.to_ascii_lowercase();
    if lower.ends_with(&format!(".{ext}")) && base.len() > ext.len() + 1 {
        return base;
    }
    // A design's name gives its exports' names: rc.json → rc.pdf.
    let stem = if lower.ends_with(".json") {
        base.get(..base.len() - 5).unwrap_or_default().to_owned()
    } else {
        base
    };
    if stem.is_empty() {
        format!("devre.{ext}")
    } else {
        format!("{stem}.{ext}")
    }
}

#[cfg(target_arch = "wasm32")]
mod web {
    use super::{Inbox, Upload};
    use wasm_bindgen::{JsCast as _, JsValue, closure::Closure};

    fn js_err(e: JsValue) -> String {
        e.as_string()
            .unwrap_or_else(|| format!("browser error: {e:?}"))
    }

    fn document() -> Result<web_sys::Document, String> {
        web_sys::window()
            .and_then(|w| w.document())
            .ok_or_else(|| "not yet supported: no browser document".to_owned())
    }

    /// Starts a download of `text` named `name`.
    pub fn download(name: &str, text: &str) -> Result<(), String> {
        download_text(name, text, "application/json")
    }

    /// Starts a download of `text` with MIME type `mime`.
    pub fn download_text(name: &str, text: &str, mime: &str) -> Result<(), String> {
        let parts = js_sys::Array::new();
        parts.push(&JsValue::from_str(text));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime);
        let blob =
            web_sys::Blob::new_with_str_sequence_and_options(&parts, &opts).map_err(js_err)?;
        download_blob(name, &blob)
    }

    /// Starts a download of binary `bytes` (a PDF) with MIME type `mime`.
    pub fn download_bytes(name: &str, bytes: &[u8], mime: &str) -> Result<(), String> {
        let parts = js_sys::Array::new();
        parts.push(&js_sys::Uint8Array::from(bytes));
        let opts = web_sys::BlobPropertyBag::new();
        opts.set_type(mime);
        let blob =
            web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts).map_err(js_err)?;
        download_blob(name, &blob)
    }

    fn download_blob(name: &str, blob: &web_sys::Blob) -> Result<(), String> {
        let document = document()?;
        let url = web_sys::Url::create_object_url_with_blob(blob).map_err(js_err)?;
        let anchor: web_sys::HtmlAnchorElement = document
            .create_element("a")
            .map_err(js_err)?
            .dyn_into()
            .map_err(|_| "not yet supported: no <a> element".to_owned())?;
        anchor.set_href(&url);
        anchor.set_download(name);
        if let Some(body) = document.body() {
            let _ = body.append_child(&anchor);
        }
        anchor.click();
        anchor.remove();
        // Give the browser time to start the download before freeing the URL.
        let revoke = Closure::once_into_js(move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        });
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                revoke.unchecked_ref(),
                60_000,
            );
        }
        Ok(())
    }

    /// Opens the browser file picker; the chosen file lands in `inbox`.
    pub fn pick(inbox: &Inbox, ctx: &egui::Context) -> Result<(), String> {
        let document = document()?;
        let input: web_sys::HtmlInputElement = document
            .create_element("input")
            .map_err(js_err)?
            .dyn_into()
            .map_err(|_| "not yet supported: no <input> element".to_owned())?;
        input.set_type("file");
        input.set_accept(".json,application/json,.cir,.sp,.spi,.spice,.net,.ckt,.hex,.ihx");
        let (inbox, ctx, picked) = (inbox.clone(), ctx.clone(), input.clone());
        let on_change = Closure::once_into_js(move || {
            let Some(file) = picked.files().and_then(|f| f.get(0)) else {
                return;
            };
            let name = file.name();
            wasm_bindgen_futures::spawn_local(async move {
                let text = if file.size() > cc_doc::MAX_DOC_BYTES as f64 {
                    Err(format!("{name}: file too large"))
                } else {
                    wasm_bindgen_futures::JsFuture::from(file.text())
                        .await
                        .map_err(js_err)
                        .and_then(|v| {
                            v.as_string()
                                .ok_or_else(|| format!("{name}: not a text file"))
                        })
                };
                inbox.put(Upload { name, text });
                ctx.request_repaint();
            });
        });
        input.set_onchange(Some(on_change.unchecked_ref()));
        input.click();
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
pub use web::{download, download_bytes, download_text, pick};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_names_are_safe_json_files() {
        assert_eq!(download_name("devre.json"), "devre.json");
        assert_eq!(download_name("/home/a/odev 3.JSON"), "odev 3.JSON");
        assert_eq!(download_name("C:\\ders\\rc"), "rc.json");
        assert_eq!(download_name("dir/"), "devre.json");
        assert_eq!(download_name("  "), "devre.json");
        assert_eq!(download_name_with("/home/a/rc.json", "pdf"), "rc.pdf");
        assert_eq!(download_name_with("liste.CSV", "csv"), "liste.CSV");
        assert_eq!(download_name_with("", "csv"), "devre.csv");
        assert_eq!(download_name_with(".json", "pdf"), "devre.pdf");
        assert_eq!(download_name("a\u{0}b"), "ab.json");
        assert!(download_name(&"x".repeat(500)).len() <= 105);
    }

    #[test]
    fn inbox_hands_over_once() {
        let inbox = Inbox::default();
        assert_eq!(inbox.take(), None);
        let up = Upload {
            name: "a.json".into(),
            text: Ok("{}".into()),
        };
        inbox.clone().put(up.clone());
        assert_eq!(inbox.take(), Some(up));
        assert_eq!(inbox.take(), None);
    }
}
