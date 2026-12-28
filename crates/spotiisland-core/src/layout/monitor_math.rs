#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub const fn width(&self) -> i32 {
        let diff = self.right - self.left;
        if diff > 0 {
            diff
        } else {
            0
        }
    }

    pub const fn height(&self) -> i32 {
        let diff = self.bottom - self.top;
        if diff > 0 {
            diff
        } else {
            0
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowPlacementResult {
    pub left_px: i32,
    pub top_px: i32,
    pub is_centered: bool,
}

pub const DEFAULT_TOP_MARGIN_DIP: f64 = 4.0;
pub const DEFAULT_SNAP_THRESHOLD_DIP: f64 = 36.0;
pub const DEFAULT_TOP_SNAP_THRESHOLD_DIP: f64 = 28.0;

pub fn compute_top_center_px(
    work_area_px: PixelRect,
    window_width_dip: f64,
    dpi_scale_x: f64,
    dpi_scale_y: f64,
    top_margin_dip: f64,
) -> WindowPlacementResult {
    let safe_scale_x = if dpi_scale_x > 0.1 { dpi_scale_x } else { 1.0 };
    let safe_scale_y = if dpi_scale_y > 0.1 { dpi_scale_y } else { 1.0 };

    let win_width_px = (window_width_dip * safe_scale_x).round() as i32;
    let left_px = work_area_px.left + ((work_area_px.width() - win_width_px) / 2);
    let top_px = work_area_px.top + (top_margin_dip * safe_scale_y).round() as i32;

    WindowPlacementResult {
        left_px,
        top_px,
        is_centered: true,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compute_snap_or_clamp_px(
    current_window_px: PixelRect,
    work_area_px: PixelRect,
    window_width_dip: f64,
    dpi_scale_x: f64,
    dpi_scale_y: f64,
    snap_threshold_dip: f64,
    top_snap_threshold_dip: f64,
    top_margin_dip: f64,
) -> WindowPlacementResult {
    let safe_scale_x = if dpi_scale_x > 0.1 { dpi_scale_x } else { 1.0 };
    let safe_scale_y = if dpi_scale_y > 0.1 { dpi_scale_y } else { 1.0 };

    let centered = compute_top_center_px(
        work_area_px,
        window_width_dip,
        safe_scale_x,
        safe_scale_y,
        top_margin_dip,
    );

    let snap_dx_px = snap_threshold_dip * safe_scale_x;
    let snap_dy_px = top_snap_threshold_dip * safe_scale_y;

    if ((current_window_px.left - centered.left_px).abs() as f64) <= snap_dx_px
        && ((current_window_px.top - centered.top_px).abs() as f64) <= snap_dy_px
    {
        return centered;
    }

    let win_width_px = if current_window_px.width() > 0 {
        current_window_px.width()
    } else {
        (window_width_dip * safe_scale_x).round() as i32
    };

    let x_pad_px = (80.0 * safe_scale_x).round() as i32;
    let y_top_pad_px = (8.0 * safe_scale_y).round() as i32;
    let y_bottom_pad_px = (80.0 * safe_scale_y).round() as i32;

    let min_left = work_area_px.left - x_pad_px;
    let max_left = (work_area_px.right - win_width_px + x_pad_px).max(min_left);

    let min_top = work_area_px.top - y_top_pad_px;
    let max_top = (work_area_px.bottom - y_bottom_pad_px).max(min_top);

    let clamped_left = current_window_px.left.clamp(min_left, max_left);
    let clamped_top = current_window_px.top.clamp(min_top, max_top);

    WindowPlacementResult {
        left_px: clamped_left,
        top_px: clamped_top,
        is_centered: false,
    }
}
