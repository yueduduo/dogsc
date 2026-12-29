use super::*;

#[test]
fn hover_waits_180_ms_and_release_only_cancels_its_owner() {
    let t = Instant::now();
    let mut hover = Request::new("walnut", true, PathBuf::new(), t);
    assert!(!hover.begin(t + Duration::from_millis(179)));
    assert!(hover.leaves("walnut"));
    assert!(!hover.leaves("felt"));
    assert!(hover.begin(t + Duration::from_millis(180)));
    assert!(!hover.begin(t + Duration::from_millis(360)));
    let mut click = Request::new("felt", false, PathBuf::new(), t);
    assert!(click.begin(t));
    assert!(!click.leaves("felt"));
}
