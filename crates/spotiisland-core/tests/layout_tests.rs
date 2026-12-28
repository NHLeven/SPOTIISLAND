use spotiisland_core::layout::monitor_math::{
    compute_snap_or_clamp_px, compute_top_center_px, PixelRect, DEFAULT_SNAP_THRESHOLD_DIP,
    DEFAULT_TOP_MARGIN_DIP, DEFAULT_TOP_SNAP_THRESHOLD_DIP,
};

#[test]
fn compute_top_center_px_centers_cleanly_on_single_standard_monitor() {
    let work_area = PixelRect::new(0, 0, 1920, 1032);
    let res = compute_top_center_px(work_area, 488.0, 1.0, 1.0, DEFAULT_TOP_MARGIN_DIP);

    assert!(res.is_centered);
    assert_eq!(res.left_px, (1920 - 488) / 2);
    assert_eq!(res.top_px, 4);
}

#[test]
fn compute_top_center_px_handles_high_dpi_laptop_and_mixed_external_monitors() {
    // High-DPI 150% laptop screen (1920x1040 physical): window is 488 * 1.5 = 732 physical px wide
    let laptop = PixelRect::new(0, 0, 1920, 1040);
    let laptop_res = compute_top_center_px(laptop, 488.0, 1.5, 1.5, DEFAULT_TOP_MARGIN_DIP);
    assert_eq!(laptop_res.left_px, (1920 - 732) / 2);
    assert_eq!(laptop_res.top_px, 6);

    // External 2560x1440 @ 100% placed to the right of laptop
    let right_ext = PixelRect::new(1920, 0, 1920 + 2560, 1392);
    let right_res = compute_top_center_px(right_ext, 488.0, 1.0, 1.0, DEFAULT_TOP_MARGIN_DIP);
    assert_eq!(right_res.left_px, 1920 + ((2560 - 488) / 2));
    assert_eq!(right_res.top_px, 4);

    // External 1920x1080 @ 100% placed to the left (negative X)
    let left_ext = PixelRect::new(-1920, 0, 0, 1032);
    let left_res = compute_top_center_px(left_ext, 488.0, 1.0, 1.0, DEFAULT_TOP_MARGIN_DIP);
    assert_eq!(left_res.left_px, -1920 + ((1920 - 488) / 2));
}

#[test]
fn compute_snap_or_clamp_px_snaps_near_top_center_and_clamps_offscreen_monitor_windows() {
    let work_area = PixelRect::new(0, 0, 2560, 1392);

    // Within snap tolerance (~20px off center 975): snaps to exact center
    let near_center = PixelRect::new(995, 12, 995 + 610, 12 + 560); // 488 * 1.25 = 610 px
    let snapped = compute_snap_or_clamp_px(
        near_center,
        work_area,
        488.0,
        1.25,
        1.25,
        DEFAULT_SNAP_THRESHOLD_DIP,
        DEFAULT_TOP_SNAP_THRESHOLD_DIP,
        DEFAULT_TOP_MARGIN_DIP,
    );
    assert!(snapped.is_centered);
    assert_eq!(snapped.left_px, (2560 - 610) / 2);
    assert_eq!(snapped.top_px, 5);

    // Far dragged or stranded on disconnected monitor X=3400: clamps inside valid monitor
    let offscreen = PixelRect::new(3400, 1600, 3400 + 610, 1600 + 560);
    let clamped = compute_snap_or_clamp_px(
        offscreen,
        work_area,
        488.0,
        1.25,
        1.25,
        DEFAULT_SNAP_THRESHOLD_DIP,
        DEFAULT_TOP_SNAP_THRESHOLD_DIP,
        DEFAULT_TOP_MARGIN_DIP,
    );
    assert!(!clamped.is_centered);
    assert!(clamped.left_px <= 2560 - 610 + 100);
    assert!(clamped.top_px <= 1392 - 100);
}
