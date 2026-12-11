//! Printing a report window to PDF. On Windows, WebView2's `PrintToPdf`
//! (Letter, 0.4 in margins, backgrounds, no browser header or footer, so the
//! page's own CSS page numbers apply); elsewhere the system print dialog.

#[cfg(windows)]
use std::path::PathBuf;

/// Prints `wv` to `path`; `done` gets the outcome (once).
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn print_to_pdf(
    wv: tauri::webview::PlatformWebview,
    path: PathBuf,
    done: impl FnOnce(Result<(), String>) + Send + 'static,
) {
    use std::sync::{Arc, Mutex};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT, ICoreWebView2_7, ICoreWebView2Environment6,
    };
    use webview2_com::PrintToPdfCompletedHandler;
    use windows::core::{HSTRING, Interface};

    let done = Arc::new(Mutex::new(Some(done)));
    let finish = {
        let done = done.clone();
        move |r: Result<(), String>| {
            if let Some(f) = done.lock().ok().and_then(|mut d| d.take()) {
                f(r);
            }
        }
    };
    let finish2 = finish.clone();
    let started = (|| -> windows::core::Result<()> {
        // SAFETY: COM calls on the webview's own (UI) thread, inside with_webview.
        unsafe {
            let core = wv.controller().CoreWebView2()?;
            let core7: ICoreWebView2_7 = core.cast()?;
            let env6: ICoreWebView2Environment6 = wv.environment().cast()?;
            let settings = env6.CreatePrintSettings()?;
            settings.SetOrientation(COREWEBVIEW2_PRINT_ORIENTATION_PORTRAIT)?;
            settings.SetPageWidth(8.5)?;
            settings.SetPageHeight(11.0)?;
            settings.SetMarginTop(0.4)?;
            settings.SetMarginBottom(0.4)?;
            settings.SetMarginLeft(0.4)?;
            settings.SetMarginRight(0.4)?;
            settings.SetScaleFactor(1.0)?;
            settings.SetShouldPrintBackgrounds(true)?;
            settings.SetShouldPrintHeaderAndFooter(false)?;
            let handler = PrintToPdfCompletedHandler::create(Box::new(move |err, ok| {
                finish2(match (err, ok) {
                    (Ok(()), true) => Ok(()),
                    (Ok(()), false) => Err("the webview could not print the PDF".into()),
                    (Err(e), _) => Err(e.to_string()),
                });
                Ok(())
            }));
            core7.PrintToPdf(&HSTRING::from(path.as_os_str()), &settings, &handler)?;
        }
        Ok(())
    })();
    if let Err(e) = started {
        finish(Err(e.to_string()));
    }
}
