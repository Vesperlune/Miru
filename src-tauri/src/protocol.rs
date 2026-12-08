use crate::state::AppState;
use tauri::{AppHandle, Manager};

pub const BACKDROP_ROUTE_PATH: &str = "__backdrop.png";

/// Validates that a requested icon filename is strictly `<1..28 hex chars>.png`
/// to prevent path traversal outside the cached icon directory.
pub fn is_valid_icon_filename(raw_path: &str) -> bool {
    let Some(stem) = raw_path.strip_suffix(".png") else {
        return false;
    };
    !stem.is_empty() && raw_path.len() <= 32 && stem.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Serves desktop backdrop PNG snapshots and cached FNV-1a hex application icons over `miruicon://`.
pub fn handle_miruicon_request(app: &AppHandle, raw_path: &str) -> tauri::http::Response<Vec<u8>> {
    if raw_path == BACKDROP_ROUTE_PATH {
        let bytes = app.state::<AppState>().backdrop_png();
        if !bytes.is_empty() {
            return tauri::http::Response::builder()
                .status(200)
                .header("Content-Type", "image/png")
                .header("Cache-Control", "no-store")
                .body(bytes)
                .unwrap();
        }
    }

    if is_valid_icon_filename(raw_path) {
        if let Some(bytes) = app.state::<AppState>().get_or_load_icon(raw_path) {
            return tauri::http::Response::builder()
                .status(200)
                .header("Content-Type", "image/png")
                .header("Cache-Control", "public, max-age=86400")
                .body(bytes)
                .unwrap();
        }
    }

    tauri::http::Response::builder()
        .status(404)
        .body(Vec::new())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_path_traversal_and_accepts_hex_png() {
        assert!(is_valid_icon_filename("0123456789abcdef.png"));
        assert!(is_valid_icon_filename("AABBCCDD.png"));
        assert!(!is_valid_icon_filename(""));
        assert!(!is_valid_icon_filename(".png"));
        assert!(!is_valid_icon_filename("../secret.png"));
        assert!(!is_valid_icon_filename("sub/0123abcd.png"));
        assert!(!is_valid_icon_filename("0123abcd.jpg"));
        assert!(!is_valid_icon_filename("not_hex_key.png"));
        assert!(!is_valid_icon_filename(&format!("{}.png", "a".repeat(29))));
    }
}
