//! The services' OWN GPU device (renders, masks and exports asked without a session): ONE device,
//! made at the first such render and reused by every later one (many renders never make more, and
//! leave no drawing behind), released on request (the next render makes a new one). The proof is
//! the process's object counts, which is why this test has a test binary of its own. Needs a GPU
//! (SKIPPED without one).

use std::path::PathBuf;

use codebrix_hmd_session::drawing_services::{self as services, RenderRequest};
use codebrix_hmd_session::drawings;

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/assets")
}

#[test]
fn renders_without_a_session_reuse_one_device_and_leave_nothing_behind() {
    let gpu = match services::service_gpu() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("SKIPPED (no GPU): {e}");
            return;
        }
    };
    drop(gpu);
    let roboto = std::fs::read(assets().join("fonts/Roboto/Roboto-Regular.ttf")).expect("Roboto");
    let open_sans = std::fs::read(assets().join("fonts/OpenSans/OpenSans-Regular.ttf")).expect("Open Sans");
    let fonts = vec![services::font_create(roboto, "Roboto", Vec::new()).unwrap(), services::font_create(open_sans, "Open Sans", Vec::new()).unwrap()];
    let set = services::font_set(&fonts).unwrap();
    let blob = std::fs::read(assets().join("cbds/basic-shapes.cbds")).expect("a fixture");
    let request = RenderRequest { width: 160, height: 90, what: 0, meaning: 0, include_background: true, safe_area_overlay: false, debug_overlay: false, layer: None };
    for _ in 0..50 {
        let read = services::read_description(&blob, &set).unwrap();
        let pixels = services::render_drawing(&services::service_gpu().unwrap(), read, &set, &request).unwrap();
        assert_eq!(pixels.len(), 160 * 90 * 4);
        assert_eq!(drawings::debug_counts().0, 0, "a render's drawing is gone when it returns");
        assert!(services::debug_counts().2, "the one device is kept between renders");
    }
    services::release_service_gpu();
    assert!(!services::debug_counts().2, "released on request");
    let read = services::read_description(&blob, &set).unwrap();
    services::render_drawing(&services::service_gpu().unwrap(), read, &set, &request).unwrap();
    assert!(services::debug_counts().2, "made again by the next render");
    services::release_service_gpu();
    for f in fonts {
        assert!(services::font_destroy(f));
    }
    assert_eq!(services::debug_counts(), (0, 0, false), "nothing of the services is held any more");
}
