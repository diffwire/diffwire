//! Keeps the window on Diffwire's own pages. Links open in the browser.

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime, Url};

pub fn guard<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("navigation")
        .on_navigation(|webview, url| {
            let dev = webview.config().build.dev_url.clone();
            let allowed = is_app_page(url, dev.filter(|_| tauri::is_dev()).as_ref());
            if !allowed {
                tracing::warn!(%url, "Blocked a page from replacing the app");
            }
            allowed
        })
        .build()
}

/// Windows serves the `tauri` scheme from `http://tauri.localhost`.
fn is_app_page(url: &Url, dev: Option<&Url>) -> bool {
    url.scheme() == "tauri"
        || (url.scheme() == "http" && url.domain() == Some("tauri.localhost"))
        || dev.is_some_and(|dev| dev.origin() == url.origin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_own_pages_may_load() {
        let url = |value: &str| Url::parse(value).unwrap();
        let dev = url("http://localhost:1420");
        assert!(is_app_page(&url("http://tauri.localhost/index.html"), None));
        assert!(is_app_page(&url("http://localhost:1420/x"), Some(&dev)));
        for outside in [
            "http://localhost:1420/",
            "https://example.org/",
            "https://tauri.localhost/",
            "http://tauri.localhost.example.org/",
            "about:blank",
        ] {
            assert!(!is_app_page(&url(outside), None), "{outside}");
        }
    }
}
