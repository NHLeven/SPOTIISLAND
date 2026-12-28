//! Direct2D (`ID2D1DCRenderTarget`) + DirectWrite renderer backed by a 32-bit
//! premultiplied BGRA DIBSection committed via Win32 `UpdateLayeredWindow`.

#[cfg(windows)]
mod imp {
    use std::mem::{size_of, ManuallyDrop};

    use windows::core::{w, Interface, PCWSTR};
    use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
    use windows::Win32::Graphics::Direct2D::Common::{
        D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_BEZIER_SEGMENT, D2D1_COLOR_F, D2D1_FIGURE_BEGIN_FILLED,
        D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED, D2D1_FIGURE_END_OPEN, D2D1_GRADIENT_STOP,
        D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_U,
    };
    use windows::Win32::Graphics::Direct2D::{
        D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1DCRenderTarget, ID2D1Factory,
        ID2D1Geometry, ID2D1LinearGradientBrush, ID2D1PathGeometry, ID2D1RadialGradientBrush,
        ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_ROUND,
        D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
        D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT, D2D1_GAMMA_2_2,
        D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        D2D1_LINE_JOIN_ROUND, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
        D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_DEFAULT,
        D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    };
    use windows::Win32::Graphics::DirectWrite::{
        DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout,
        DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
        DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL,
        DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LINE_METRICS, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
        DWRITE_PARAGRAPH_ALIGNMENT_NEAR, DWRITE_TEXT_ALIGNMENT_CENTER,
        DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
        DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
        DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
    };
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
        SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
    };
    use windows::Foundation::Numerics::Matrix3x2;
    use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

    use crate::ui::layout::{
        compute_compact_layout, compute_expanded_layout, compute_lyric_rows, compute_shell_rect,
        volume_knob_center_x, RectF, CANVAS_HEIGHT, CANVAS_WIDTH, VOLUME_KNOB_DIAMETER,
    };
    use crate::ui::state::{
        compute_glass_background_rgba, compute_glass_border_rgba, format_time_ms, AlbumArtImage,
        HoverTarget, UiState,
    };

    const FONT_PRIMARY: PCWSTR = w!("Segoe UI Variable Text");

    struct DibSurface {
        mem_dc: HDC,
        bitmap: HBITMAP,
        old_obj: HGDIOBJ,
        width_px: i32,
        height_px: i32,
    }

    impl DibSurface {
        fn new(width_px: i32, height_px: i32) -> windows::core::Result<Self> {
            unsafe {
                let mem_dc = CreateCompatibleDC(HDC::default());
                let bmi = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: width_px,
                        biHeight: -height_px, // top-down DIB
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: BI_RGB.0,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
                let bitmap = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0)?;
                let old_obj = SelectObject(mem_dc, HGDIOBJ(bitmap.0));
                Ok(Self {
                    mem_dc,
                    bitmap,
                    old_obj,
                    width_px,
                    height_px,
                })
            }
        }
    }

    impl Drop for DibSurface {
        fn drop(&mut self) {
            unsafe {
                if !self.mem_dc.is_invalid() {
                    if !self.old_obj.is_invalid() {
                        let _ = SelectObject(self.mem_dc, self.old_obj);
                    }
                    if !self.bitmap.is_invalid() {
                        let _ = DeleteObject(HGDIOBJ(self.bitmap.0));
                    }
                    let _ = DeleteDC(self.mem_dc);
                }
            }
        }
    }

    pub struct IslandRenderer {
        d2d_factory: ID2D1Factory,
        dwrite_factory: IDWriteFactory,
        rt: ID2D1DCRenderTarget,
        round_stroke: ID2D1StrokeStyle,

        fmt_title: IDWriteTextFormat,
        fmt_artist: IDWriteTextFormat,
        fmt_badge: IDWriteTextFormat,
        fmt_compact_status: IDWriteTextFormat,
        fmt_lyrics_status: IDWriteTextFormat,
        fmt_lyric_active: IDWriteTextFormat,
        fmt_lyric_inactive: IDWriteTextFormat,
        fmt_trans_active: IDWriteTextFormat,
        fmt_trans_inactive: IDWriteTextFormat,
        fmt_line_time: IDWriteTextFormat,
        fmt_time_left: IDWriteTextFormat,
        fmt_time_right: IDWriteTextFormat,
        fmt_small_pill: IDWriteTextFormat,
        fmt_repeat_one: IDWriteTextFormat,
        fmt_translate_glyph: IDWriteTextFormat,

        dib: DibSurface,
        dpi_scale: f32,

        cached_art_gen: u64,
        cached_art_bitmap: Option<ID2D1Bitmap>,
    }

    impl IslandRenderer {
        pub fn new(dpi_scale: f32) -> windows::core::Result<Self> {
            let scale = dpi_scale.clamp(1.0, 4.0);
            unsafe {
                let d2d_factory: ID2D1Factory =
                    D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
                let dwrite_factory: IDWriteFactory =
                    DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

                let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0 * scale,
                    dpiY: 96.0 * scale,
                    usage: D2D1_RENDER_TARGET_USAGE_NONE,
                    minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
                };
                let rt = d2d_factory.CreateDCRenderTarget(&rt_props)?;

                let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 4.0,
                    ..Default::default()
                };
                let round_stroke = d2d_factory.CreateStrokeStyle(&stroke_props, None)?;

                let fmt_title = make_text_format(
                    &dwrite_factory,
                    13.5,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    true,
                )?;
                let fmt_artist = make_text_format(
                    &dwrite_factory,
                    11.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    true,
                )?;
                let fmt_badge = make_text_format(
                    &dwrite_factory,
                    9.5,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    false,
                )?;
                let fmt_compact_status = make_text_format(
                    &dwrite_factory,
                    11.0,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    true,
                )?;
                let fmt_lyrics_status = make_text_format(
                    &dwrite_factory,
                    12.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    true,
                    false,
                )?;
                let fmt_lyric_active = make_text_format(
                    &dwrite_factory,
                    14.5,
                    DWRITE_FONT_WEIGHT_BOLD,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                    true,
                    false,
                )?;
                let fmt_lyric_inactive = make_text_format(
                    &dwrite_factory,
                    13.0,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                    true,
                    false,
                )?;
                let fmt_trans_active = make_text_format(
                    &dwrite_factory,
                    12.0,
                    DWRITE_FONT_WEIGHT_MEDIUM,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                    true,
                    false,
                )?;
                let fmt_trans_inactive = make_text_format(
                    &dwrite_factory,
                    11.0,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                    true,
                    false,
                )?;
                let fmt_line_time = make_text_format(
                    &dwrite_factory,
                    9.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    false,
                )?;
                let fmt_time_left = make_text_format(
                    &dwrite_factory,
                    10.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    false,
                )?;
                let fmt_time_right = make_text_format(
                    &dwrite_factory,
                    10.5,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    false,
                )?;
                let fmt_small_pill = make_text_format(
                    &dwrite_factory,
                    10.5,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    false,
                )?;
                let fmt_repeat_one = make_text_format(
                    &dwrite_factory,
                    7.5,
                    DWRITE_FONT_WEIGHT_BOLD,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    false,
                )?;
                let fmt_translate_glyph = make_text_format(
                    &dwrite_factory,
                    11.5,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                    false,
                    false,
                )?;

                let width_px = (CANVAS_WIDTH * scale).round() as i32;
                let height_px = (CANVAS_HEIGHT * scale).round() as i32;
                let dib = DibSurface::new(width_px, height_px)?;

                Ok(Self {
                    d2d_factory,
                    dwrite_factory,
                    rt,
                    round_stroke,
                    fmt_title,
                    fmt_artist,
                    fmt_badge,
                    fmt_compact_status,
                    fmt_lyrics_status,
                    fmt_lyric_active,
                    fmt_lyric_inactive,
                    fmt_trans_active,
                    fmt_trans_inactive,
                    fmt_line_time,
                    fmt_time_left,
                    fmt_time_right,
                    fmt_small_pill,
                    fmt_repeat_one,
                    fmt_translate_glyph,
                    dib,
                    dpi_scale: scale,
                    cached_art_gen: u64::MAX,
                    cached_art_bitmap: None,
                })
            }
        }

        pub fn set_dpi_scale(&mut self, dpi_scale: f32) -> windows::core::Result<()> {
            let scale = dpi_scale.clamp(1.0, 4.0);
            if (scale - self.dpi_scale).abs() < 0.01 {
                return Ok(());
            }
            self.dpi_scale = scale;
            let width_px = (CANVAS_WIDTH * scale).round() as i32;
            let height_px = (CANVAS_HEIGHT * scale).round() as i32;
            self.dib = DibSurface::new(width_px, height_px)?;
            unsafe {
                self.rt.SetDpi(96.0 * scale, 96.0 * scale);
            }
            Ok(())
        }

        pub fn render_and_present(
            &mut self,
            hwnd: HWND,
            state: &UiState,
            window_pos_px: Option<(i32, i32)>,
        ) -> windows::core::Result<()> {
            self.sync_album_art_bitmap(state)?;

            unsafe {
                let bind_rect = RECT {
                    left: 0,
                    top: 0,
                    right: self.dib.width_px,
                    bottom: self.dib.height_px,
                };
                self.rt.BindDC(self.dib.mem_dc, &bind_rect)?;
                self.rt.BeginDraw();
                self.rt.SetTransform(&identity_matrix());
                self.rt.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));

                if state.visibility_opacity > 0.005 {
                    let _ = self.draw_island(state);
                }

                let _ = self.rt.EndDraw(None, None);

                let screen_dc = GetDC(HWND::default());
                let size = SIZE {
                    cx: self.dib.width_px,
                    cy: self.dib.height_px,
                };
                let src_pt = POINT { x: 0, y: 0 };
                let dst_pt = window_pos_px.map(|(x, y)| POINT { x, y });
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = UpdateLayeredWindow(
                    hwnd,
                    screen_dc,
                    dst_pt.as_ref().map(|p| p as *const POINT),
                    Some(&size),
                    self.dib.mem_dc,
                    Some(&src_pt),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                let _ = ReleaseDC(HWND::default(), screen_dc);
            }

            Ok(())
        }

        fn sync_album_art_bitmap(&mut self, state: &UiState) -> windows::core::Result<()> {
            if self.cached_art_gen == state.album_art_generation {
                return Ok(());
            }
            self.cached_art_gen = state.album_art_generation;
            self.cached_art_bitmap = None;

            if let Some(ref img) = state.album_art {
                self.cached_art_bitmap = Some(self.upload_bitmap(img)?);
            }
            Ok(())
        }

        fn upload_bitmap(&self, img: &AlbumArtImage) -> windows::core::Result<ID2D1Bitmap> {
            unsafe {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                self.rt.CreateBitmap(
                    D2D_SIZE_U {
                        width: img.width,
                        height: img.height,
                    },
                    Some(img.bgra_premultiplied.as_ptr() as *const core::ffi::c_void),
                    img.width * 4,
                    &props,
                )
            }
        }

        fn draw_island(&self, state: &UiState) -> windows::core::Result<()> {
            let shell = compute_shell_rect(state);
            let r = state.shell_radius;

            // Apply visibility scale (around top-center of shell) + vertical offset
            let pivot_x = shell.center_x();
            let pivot_y = shell.y;
            let scale = state.visibility_scale;
            let tx = pivot_x * (1.0 - scale);
            let ty = pivot_y * (1.0 - scale) + state.visibility_offset_y;
            let xform = Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: tx,
                M32: ty,
            };

            unsafe {
                self.rt.SetTransform(&xform);

                // Push top-level opacity layer when animating visibility
                let use_vis_layer = state.visibility_opacity < 0.995;
                if use_vis_layer {
                    push_layer_with_mask(
                        &self.rt,
                        D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: CANVAS_WIDTH,
                            bottom: CANVAS_HEIGHT,
                        },
                        None,
                        state.visibility_opacity,
                    );
                }

                // 1. Soft rounded drop shadow behind shell
                self.draw_drop_shadow(shell, r)?;

                // 2. Clipped frosted adaptive glass body
                let shell_rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(shell),
                    radiusX: r,
                    radiusY: r,
                };
                let shell_geom = self.d2d_factory.CreateRoundedRectangleGeometry(&shell_rr)?;
                let shell_mask: ID2D1Geometry = shell_geom.cast()?;

                push_layer_with_mask(&self.rt, to_d2d_rect(shell), Some(shell_mask), 1.0);

                // Adaptive Glass vertical gradient background
                let (top_bg, bot_bg) =
                    compute_glass_background_rgba(state.backdrop_rgb, state.accent_rgb);
                let bg_brush = self.make_linear_gradient(
                    shell.center_x(),
                    shell.y,
                    shell.center_x(),
                    shell.bottom(),
                    top_bg,
                    bot_bg,
                )?;
                self.rt.FillRectangle(&to_d2d_rect(shell), &bg_brush);

                // Top specular glass sheen (22 DIPs tall)
                let sheen_rect = RectF::new(shell.x, shell.y, shell.w, 22.0);
                let sheen_brush = self.make_linear_gradient(
                    sheen_rect.center_x(),
                    sheen_rect.y,
                    sheen_rect.center_x(),
                    sheen_rect.bottom(),
                    [1.0, 1.0, 1.0, 0x22 as f32 / 255.0],
                    [1.0, 1.0, 1.0, 0.0],
                )?;
                self.rt.FillRectangle(&to_d2d_rect(sheen_rect), &sheen_brush);

                // Subtle dynamic track accent ambient radial glow (opacity 0.28)
                let accent = rgb_f(state.accent_rgb, 0.28);
                let glow_brush = self.make_radial_gradient(
                    shell.center_x(),
                    shell.y + shell.h * 0.05,
                    shell.w * 0.85,
                    shell.h * 0.65,
                    accent,
                    [0.035, 0.035, 0.051, 0.0],
                )?;
                self.rt.FillRectangle(&to_d2d_rect(shell), &glow_brush);

                // 3. Compact pill layer (crossfades out during morph)
                let compact_alpha = (1.0 - (state.morph_t / 0.35)).clamp(0.0, 1.0);
                if compact_alpha > 0.01 {
                    if compact_alpha < 0.995 {
                        push_layer_with_mask(&self.rt, to_d2d_rect(shell), None, compact_alpha);
                    }
                    self.draw_compact_layer(state, shell)?;
                    if compact_alpha < 0.995 {
                        self.rt.PopLayer();
                    }
                }

                // 4. Expanded card layer (crossfades in during morph)
                let expanded_alpha = ((state.morph_t - 0.18) / 0.65).clamp(0.0, 1.0);
                if expanded_alpha > 0.01 {
                    if expanded_alpha < 0.995 {
                        push_layer_with_mask(&self.rt, to_d2d_rect(shell), None, expanded_alpha);
                    }
                    self.draw_expanded_layer(state, shell)?;
                    if expanded_alpha < 0.995 {
                        self.rt.PopLayer();
                    }
                }

                self.rt.PopLayer(); // End rounded shell clip

                // 5. Crisp 1px Adaptive Glass border
                let (top_border, bot_border) = compute_glass_border_rgba(state.backdrop_rgb);
                let border_brush = self.make_linear_gradient(
                    shell.center_x(),
                    shell.y,
                    shell.center_x(),
                    shell.bottom(),
                    top_border,
                    bot_border,
                )?;
                let border_rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(shell.inset(0.5, 0.5)),
                    radiusX: (r - 0.5).max(0.0),
                    radiusY: (r - 0.5).max(0.0),
                };
                self.rt.DrawRoundedRectangle(&border_rr, &border_brush, 1.0, None);

                if use_vis_layer {
                    self.rt.PopLayer();
                }
                self.rt.SetTransform(&identity_matrix());
            }

            Ok(())
        }

        fn draw_drop_shadow(&self, shell: RectF, radius: f32) -> windows::core::Result<()> {
            let layers = [
                (14.0f32, 7.0f32, 0.032f32),
                (10.5, 5.8, 0.048),
                (7.5, 4.6, 0.068),
                (4.8, 3.4, 0.090),
                (2.4, 2.2, 0.110),
            ];
            unsafe {
                for (spread, y_off, alpha) in layers {
                    let brush = self.make_solid([0.0, 0.0, 0.0, alpha])?;
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: shell.x - spread,
                            top: shell.y - spread * 0.4 + y_off,
                            right: shell.right() + spread,
                            bottom: shell.bottom() + spread + y_off,
                        },
                        radiusX: radius + spread * 0.7,
                        radiusY: radius + spread * 0.7,
                    };
                    self.rt.FillRoundedRectangle(&rr, &brush);
                }
            }
            Ok(())
        }

        fn draw_compact_layer(&self, state: &UiState, shell: RectF) -> windows::core::Result<()> {
            let layout = compute_compact_layout(shell);
            let accent_col = rgb_f(state.accent_rgb, 1.0);

            unsafe {
                // Circular album art / status dot on left (23×23)
                let art_rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(layout.album_art),
                    radiusX: layout.album_art.w * 0.5,
                    radiusY: layout.album_art.h * 0.5,
                };
                let bg = self.make_solid([1.0, 1.0, 1.0, 0x20 as f32 / 255.0])?;
                self.rt.FillRoundedRectangle(&art_rr, &bg);

                if state.has_track {
                    if let Some(ref bmp) = self.cached_art_bitmap {
                        self.draw_rounded_bitmap(bmp, layout.album_art, layout.album_art.w * 0.5)?;
                    } else {
                        let dot_brush = self.make_solid(accent_col)?;
                        self.rt.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: D2D_POINT_2F {
                                    x: layout.album_art.center_x(),
                                    y: layout.album_art.center_y(),
                                },
                                radiusX: 4.5,
                                radiusY: 4.5,
                            },
                            &dot_brush,
                        );
                    }
                } else {
                    let dot_brush = self.make_solid(accent_col)?;
                    self.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: layout.album_art.center_x(),
                                y: layout.album_art.center_y(),
                            },
                            radiusX: 4.5,
                            radiusY: 4.5,
                        },
                        &dot_brush,
                    );
                }

                // Right side: 16-band textless animated light bar when connected
                if state.connected {
                    let bar_count = 16usize;
                    let bar_w = 2.8f32;
                    let gap = 3.2f32;
                    let max_h = 18.0f32;
                    let total_w = (bar_count as f32) * bar_w + ((bar_count - 1) as f32) * gap;
                    let start_x = layout.eq_area.center_x() - total_w * 0.5;
                    let cy = layout.eq_area.center_y();

                    for i in 0..bar_count {
                        let lvl = state.eq_levels[i].clamp(0.0, 1.0);
                        let scale_y = if state.is_playing {
                            0.16 + 0.84 * lvl
                        } else {
                            let dist = ((i as f32) - 7.5).abs() / 8.0;
                            0.15 + (1.0 - dist) * 0.10
                        };
                        let h = (max_h * scale_y).max(2.6);
                        let dist = ((i as f32) - 7.5).abs() / 8.0;
                        let alpha = (1.0 - dist * 0.28).clamp(0.5, 1.0);
                        let brush = self.make_solid(rgb_f(state.accent_rgb, alpha))?;
                        let bx = start_x + (i as f32) * (bar_w + gap);
                        let rr = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: bx,
                                top: cy - h * 0.5,
                                right: bx + bar_w,
                                bottom: cy + h * 0.5,
                            },
                            radiusX: 1.4,
                            radiusY: 1.4,
                        };
                        self.rt.FillRoundedRectangle(&rr, &brush);
                    }
                } else {
                    // Disconnected status pill: amber dot + "Chờ Spotify..."
                    let dot_x = layout.eq_area.x + 12.0;
                    let dot_y = layout.eq_area.center_y();
                    let amber = self.make_solid([0xF5 as f32 / 255.0, 0xA6 as f32 / 255.0, 0x23 as f32 / 255.0, 1.0])?;
                    self.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F { x: dot_x, y: dot_y },
                            radiusX: 3.25,
                            radiusY: 3.25,
                        },
                        &amber,
                    );
                    let txt_brush = self.make_solid([1.0, 1.0, 1.0, 0xB8 as f32 / 255.0])?;
                    let txt_rect = RectF::new(
                        dot_x + 8.0,
                        layout.eq_area.y,
                        (layout.eq_area.right() - dot_x - 8.0).max(20.0),
                        layout.eq_area.h,
                    );
                    self.draw_text("Chờ Spotify...", &self.fmt_compact_status, txt_rect, &txt_brush);
                }
            }
            Ok(())
        }

        fn draw_expanded_layer(&self, state: &UiState, shell: RectF) -> windows::core::Result<()> {
            let exp = compute_expanded_layout(shell, state.lyrics_height);
            self.draw_header(state, &exp)?;
            self.draw_lyrics_viewport(state, &exp)?;
            self.draw_seek_section(state, &exp)?;
            self.draw_controls_row(state, &exp)?;
            self.draw_volume_bar(state, &exp)?;
            Ok(())
        }

        fn draw_header(
            &self,
            state: &UiState,
            exp: &crate::ui::layout::ExpandedLayout,
        ) -> windows::core::Result<()> {
            unsafe {
                // Album art container (42×42, r=10)
                let art_bg = self.make_solid([1.0, 1.0, 1.0, 0x1E as f32 / 255.0])?;
                let art_rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(exp.album_art),
                    radiusX: 10.0,
                    radiusY: 10.0,
                };
                self.rt.FillRoundedRectangle(&art_rr, &art_bg);

                if let Some(ref bmp) = self.cached_art_bitmap {
                    self.draw_rounded_bitmap(bmp, exp.album_art, 10.0)?;
                } else {
                    self.draw_music_note_icon(exp.album_art, rgb_f(state.accent_rgb, 0.95))?;
                }

                // Track Title
                let title_brush = self.make_solid([1.0, 1.0, 1.0, 0.96])?;
                self.draw_text(&state.title, &self.fmt_title, exp.title_area, &title_brush);

                // Artist + Sync/Lyrics Source Badge
                let badge_text = if !state.sync_source_label.is_empty() {
                    if !state.lyrics_provider.is_empty() {
                        format!("{} · {}", state.sync_source_label, state.lyrics_provider)
                    } else {
                        state.sync_source_label.clone()
                    }
                } else if !state.lyrics_provider.is_empty() {
                    state.lyrics_provider.clone()
                } else {
                    String::new()
                };

                let badge_w = if badge_text.is_empty() {
                    0.0
                } else {
                    (badge_text.chars().count() as f32 * 5.6 + 14.0).clamp(44.0, 118.0)
                };

                let artist_rect = if badge_w > 0.0 {
                    RectF::new(
                        exp.artist_area.x,
                        exp.artist_area.y,
                        (exp.artist_area.w - badge_w - 6.0).max(40.0),
                        exp.artist_area.h,
                    )
                } else {
                    exp.artist_area
                };
                let artist_brush = self.make_solid([1.0, 1.0, 1.0, 0.68])?;
                self.draw_text(&state.artist, &self.fmt_artist, artist_rect, &artist_brush);

                if badge_w > 0.0 {
                    let badge_rect = RectF::new(
                        exp.artist_area.right() - badge_w,
                        exp.artist_area.y + 1.0,
                        badge_w,
                        15.0,
                    );
                    let badge_bg = self.make_solid([1.0, 1.0, 1.0, 0x1E as f32 / 255.0])?;
                    let brr = D2D1_ROUNDED_RECT {
                        rect: to_d2d_rect(badge_rect),
                        radiusX: 6.0,
                        radiusY: 6.0,
                    };
                    self.rt.FillRoundedRectangle(&brr, &badge_bg);
                    let badge_fg = self.make_solid([1.0, 1.0, 1.0, 0.82])?;
                    self.draw_text(&badge_text, &self.fmt_badge, badge_rect, &badge_fg);
                }

                // Like button
                self.draw_icon_hover_circle(exp.like_btn, state.hover == HoverTarget::Like)?;
                let heart_col = if state.is_liked {
                    rgb_f(state.accent_rgb, 1.0)
                } else {
                    [1.0, 1.0, 1.0, 0x75 as f32 / 255.0]
                };
                self.draw_heart_icon(exp.like_btn, heart_col)?;

                // Collapse chevron button
                self.draw_icon_hover_circle(
                    exp.collapse_btn,
                    state.hover == HoverTarget::Collapse,
                )?;
                self.draw_collapse_chevron(exp.collapse_btn)?;
            }
            Ok(())
        }

        fn draw_lyrics_viewport(
            &self,
            state: &UiState,
            exp: &crate::ui::layout::ExpandedLayout,
        ) -> windows::core::Result<()> {
            let box_r = exp.lyrics_box;
            unsafe {
                // Dark frosted lyrics well
                let well_bg = self.make_solid([0.0, 0.0, 0.0, 0x20 as f32 / 255.0])?;
                let well_border = self.make_solid([1.0, 1.0, 1.0, 0x18 as f32 / 255.0])?;
                let rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(box_r),
                    radiusX: 15.0,
                    radiusY: 15.0,
                };
                self.rt.FillRoundedRectangle(&rr, &well_bg);
                self.rt.DrawRoundedRectangle(&rr, &well_border, 1.0, None);

                if state.lyrics_lines.is_empty() {
                    let status_brush = self.make_solid([1.0, 1.0, 1.0, 0.68])?;
                    self.draw_text(
                        &state.lyrics_status_text,
                        &self.fmt_lyrics_status,
                        box_r.inset(16.0, 10.0),
                        &status_brush,
                    );
                    return Ok(());
                }

                // Clip lyrics scroll content cleanly to viewport
                self.rt.PushAxisAlignedClip(
                    &to_d2d_rect(box_r.inset(2.0, 2.0)),
                    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );

                let (rows, _) = compute_lyric_rows(
                    &state.lyrics_lines,
                    box_r.w,
                    box_r.h,
                    state.is_translation_enabled,
                );

                let row_pad_x = 12.0;
                let text_w = (box_r.w - row_pad_x * 2.0 - 12.0).max(120.0);
                let text_x = box_r.x + (box_r.w - text_w) * 0.5;

                for row in &rows {
                    let screen_y = box_r.y + row.y - state.lyrics_scroll_y;
                    if screen_y + row.height < box_r.y - 8.0 || screen_y > box_r.bottom() + 8.0 {
                        continue;
                    }

                    let line = &state.lyrics_lines[row.index];
                    let row_cy = screen_y + row.height * 0.5;

                    // Vertical edge fade mask matching WPF OpacityMask (0..22% top, 78..100% bottom)
                    let rel_y = ((row_cy - box_r.y) / box_r.h.max(1.0)).clamp(0.0, 1.0);
                    let edge_alpha = if rel_y < 0.22 {
                        (rel_y / 0.22).clamp(0.08, 1.0)
                    } else if rel_y > 0.78 {
                        ((1.0 - rel_y) / 0.22).clamp(0.08, 1.0)
                    } else {
                        1.0
                    };

                    let is_hovered = state.hover_lyric_index == Some(row.index);
                    let row_rect = RectF::new(box_r.x + 6.0, screen_y, box_r.w - 12.0, row.height);

                    if line.is_active {
                        let pill_bg =
                            self.make_solid([1.0, 1.0, 1.0, (0x1E as f32 / 255.0) * edge_alpha])?;
                        let prr = D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(row_rect),
                            radiusX: 10.0,
                            radiusY: 10.0,
                        };
                        self.rt.FillRoundedRectangle(&prr, &pill_bg);
                    } else if is_hovered {
                        let pill_bg =
                            self.make_solid([1.0, 1.0, 1.0, (0x16 as f32 / 255.0) * edge_alpha])?;
                        let prr = D2D1_ROUNDED_RECT {
                            rect: to_d2d_rect(row_rect),
                            radiusX: 10.0,
                            radiusY: 10.0,
                        };
                        self.rt.FillRoundedRectangle(&prr, &pill_bg);
                    }

                    // Line timestamp on right when active or hovered
                    if !line.formatted_time.is_empty() && (line.is_active || is_hovered) {
                        let t_alpha = if is_hovered { 0.92 } else { 0.52 } * edge_alpha;
                        let t_brush = self.make_solid([1.0, 1.0, 1.0, t_alpha])?;
                        let t_rect = RectF::new(row_rect.right() - 42.0, row_rect.y, 34.0, row_rect.h);
                        self.draw_text(&line.formatted_time, &self.fmt_line_time, t_rect, &t_brush);
                    }

                    // Main lyric line (with smooth left-to-right karaoke vocal sweep when active!)
                    let main_y = screen_y + 5.0;
                    if line.is_active {
                        self.draw_karaoke_swept_text(
                            &line.text,
                            &self.fmt_lyric_active,
                            RectF::new(text_x, main_y, text_w, row.main_height + 4.0),
                            state.active_line_progress as f32,
                            [1.0, 1.0, 1.0, (0x5A as f32 / 255.0) * edge_alpha],
                            [1.0, 1.0, 1.0, edge_alpha],
                        )?;
                    } else {
                        let alpha = if line.is_past {
                            (0x56 as f32 / 255.0) * edge_alpha
                        } else {
                            (0x8E as f32 / 255.0) * edge_alpha
                        };
                        let brush = self.make_solid([1.0, 1.0, 1.0, alpha])?;
                        self.draw_text(
                            &line.text,
                            &self.fmt_lyric_inactive,
                            RectF::new(text_x, main_y, text_w, row.main_height + 4.0),
                            &brush,
                        );
                    }

                    // Translated Vietnamese line underneath when enabled
                    if state.is_translation_enabled && row.trans_height > 0.0 {
                        if let Some(ref trans) = line.translated_text {
                            let trans_y = main_y + row.main_height + 2.5;
                            let trans_rect =
                                RectF::new(text_x, trans_y, text_w, row.trans_height + 4.0);
                            if line.is_active {
                                self.draw_karaoke_swept_text(
                                    trans,
                                    &self.fmt_trans_active,
                                    trans_rect,
                                    state.active_line_progress as f32,
                                    [
                                        0xB8 as f32 / 255.0,
                                        0xEE as f32 / 255.0,
                                        0xCC as f32 / 255.0,
                                        (0x4C as f32 / 255.0) * edge_alpha,
                                    ],
                                    [
                                        0xC6 as f32 / 255.0,
                                        0xF7 as f32 / 255.0,
                                        0xD8 as f32 / 255.0,
                                        (0xF2 as f32 / 255.0) * edge_alpha,
                                    ],
                                )?;
                            } else {
                                let alpha = if line.is_past {
                                    (0x44 as f32 / 255.0) * edge_alpha
                                } else {
                                    (0x74 as f32 / 255.0) * edge_alpha
                                };
                                let brush = self.make_solid([
                                    0xB8 as f32 / 255.0,
                                    0xEE as f32 / 255.0,
                                    0xCC as f32 / 255.0,
                                    alpha,
                                ])?;
                                self.draw_text(trans, &self.fmt_trans_inactive, trans_rect, &brush);
                            }
                        }
                    }
                }

                self.rt.PopAxisAlignedClip();

                // Floating "↓ Về câu đang phát" button during manual scroll
                if state.is_manual_scrolling {
                    let hovered = state.hover == HoverTarget::ResumeSync;
                    let pill_bg = self.make_solid([
                        0.08,
                        0.09,
                        0.12,
                        if hovered { 0.94 } else { 0.84 },
                    ])?;
                    let pill_border = self.make_solid([1.0, 1.0, 1.0, 0.28])?;
                    let prr = D2D1_ROUNDED_RECT {
                        rect: to_d2d_rect(exp.resume_sync_btn),
                        radiusX: 12.0,
                        radiusY: 12.0,
                    };
                    self.rt.FillRoundedRectangle(&prr, &pill_bg);
                    self.rt.DrawRoundedRectangle(&prr, &pill_border, 1.0, None);
                    let fg = self.make_solid([1.0, 1.0, 1.0, 0.94])?;
                    self.draw_text("↓ Về câu đang phát", &self.fmt_small_pill, exp.resume_sync_btn, &fg);
                }
            }
            Ok(())
        }

        /// Draws active karaoke text dimly, then clips horizontally left-to-right at
        /// `progress` (handling wrapped multi-line layouts cleanly) to render bright swept text.
        fn draw_karaoke_swept_text(
            &self,
            text: &str,
            format: &IDWriteTextFormat,
            rect: RectF,
            progress: f32,
            dim_rgba: [f32; 4],
            bright_rgba: [f32; 4],
        ) -> windows::core::Result<()> {
            let wide: Vec<u16> = text.encode_utf16().collect();
            if wide.is_empty() {
                return Ok(());
            }

            unsafe {
                let layout: IDWriteTextLayout = self.dwrite_factory.CreateTextLayout(
                    &wide,
                    format,
                    rect.w.max(10.0),
                    rect.h.max(10.0),
                )?;

                let origin = D2D_POINT_2F {
                    x: rect.x,
                    y: rect.y,
                };
                let dim_brush = self.make_solid(dim_rgba)?;
                self.rt.DrawTextLayout(
                    origin,
                    &layout,
                    &dim_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );

                let prog = progress.clamp(0.0, 1.0);
                if prog <= 0.002 {
                    return Ok(());
                }

                let bright_brush = self.make_solid(bright_rgba)?;
                if prog >= 0.998 {
                    self.rt.DrawTextLayout(
                        origin,
                        &layout,
                        &bright_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                    return Ok(());
                }

                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                let line_count = metrics.lineCount.clamp(1, 6) as usize;

                if line_count == 1 {
                    let left_x = rect.x + metrics.left;
                    let sweep_right = left_x + metrics.width * prog;
                    let clip = D2D_RECT_F {
                        left: rect.x,
                        top: rect.y,
                        right: sweep_right,
                        bottom: rect.bottom(),
                    };
                    self.rt
                        .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                    self.rt.DrawTextLayout(
                        origin,
                        &layout,
                        &bright_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                    self.rt.PopAxisAlignedClip();
                } else {
                    // Multi-line wrapped karaoke sweep: sweep each wrapped sub-line sequentially
                    let mut line_metrics = vec![DWRITE_LINE_METRICS::default(); line_count];
                    let mut actual_lines = 0u32;
                    let _ = layout.GetLineMetrics(Some(&mut line_metrics), &mut actual_lines);
                    let n = (actual_lines as usize).clamp(1, line_count);
                    let total_chars: f32 = line_metrics[..n]
                        .iter()
                        .map(|m| m.length.max(1) as f32)
                        .sum::<f32>()
                        .max(1.0);

                    let mut acc_chars = 0.0f32;
                    let mut cur_y = rect.y;
                    let text_left = rect.x + metrics.left;
                    let text_w = metrics.width.max(1.0);

                    for lm in &line_metrics[..n] {
                        let share_start = acc_chars / total_chars;
                        let share_len = (lm.length.max(1) as f32) / total_chars;
                        acc_chars += lm.length.max(1) as f32;
                        let sub_prog = ((prog - share_start) / share_len.max(0.001)).clamp(0.0, 1.0);
                        let sub_h = lm.height.max(12.0);

                        if sub_prog > 0.001 {
                            let clip = D2D_RECT_F {
                                left: rect.x,
                                top: cur_y,
                                right: text_left + text_w * sub_prog,
                                bottom: cur_y + sub_h,
                            };
                            self.rt
                                .PushAxisAlignedClip(&clip, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
                            self.rt.DrawTextLayout(
                                origin,
                                &layout,
                                &bright_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            );
                            self.rt.PopAxisAlignedClip();
                        }
                        cur_y += sub_h;
                    }
                }
            }

            Ok(())
        }

        fn draw_seek_section(
            &self,
            state: &UiState,
            exp: &crate::ui::layout::ExpandedLayout,
        ) -> windows::core::Result<()> {
            let track = exp.seek_track_visual;
            let frac = (state.display_position_ms / (state.duration_ms.max(1) as f64)).clamp(0.0, 1.0)
                as f32;
            let fill_w = (track.w * frac).clamp(0.0, track.w);

            unsafe {
                // Background groove
                let bg = self.make_solid([1.0, 1.0, 1.0, 0.22])?;
                let bg_rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(track),
                    radiusX: 2.0,
                    radiusY: 2.0,
                };
                self.rt.FillRoundedRectangle(&bg_rr, &bg);

                // Accent fill
                if fill_w > 0.5 {
                    let fill_brush = self.make_solid(rgb_f(state.accent_rgb, 0.96))?;
                    let fill_rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: track.x,
                            top: track.y,
                            right: track.x + fill_w,
                            bottom: track.bottom(),
                        },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    };
                    self.rt.FillRoundedRectangle(&fill_rr, &fill_brush);
                }

                // Smooth circular thumb
                let thumb_r = if state.is_seeking || state.hover == HoverTarget::SeekTrack {
                    6.0
                } else {
                    4.5
                };
                let thumb_brush = self.make_solid([1.0, 1.0, 1.0, 0.98])?;
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: track.x + fill_w,
                            y: track.center_y(),
                        },
                        radiusX: thumb_r,
                        radiusY: thumb_r,
                    },
                    &thumb_brush,
                );

                // Timestamps
                let time_brush = self.make_solid([1.0, 1.0, 1.0, 0.65])?;
                let elapsed = format_time_ms(state.display_position_ms.round() as i64);
                let total = format_time_ms(state.duration_ms);
                self.draw_text(&elapsed, &self.fmt_time_left, exp.time_elapsed, &time_brush);
                self.draw_text(&total, &self.fmt_time_right, exp.time_duration, &time_brush);
            }
            Ok(())
        }

        fn draw_controls_row(
            &self,
            state: &UiState,
            exp: &crate::ui::layout::ExpandedLayout,
        ) -> windows::core::Result<()> {
            let spotify_green = [0x1D as f32 / 255.0, 0xB9 as f32 / 255.0, 0x54 as f32 / 255.0, 1.0];

            unsafe {
                // 1. Translate (A/文) button on left
                if state.is_translation_enabled {
                    let active_bg = self.make_solid([1.0, 1.0, 1.0, 0x24 as f32 / 255.0])?;
                    self.rt.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: D2D_POINT_2F {
                                x: exp.translate_btn.center_x(),
                                y: exp.translate_btn.center_y(),
                            },
                            radiusX: 14.0,
                            radiusY: 14.0,
                        },
                        &active_bg,
                    );
                } else {
                    self.draw_icon_hover_circle(
                        exp.translate_btn,
                        state.hover == HoverTarget::Translate,
                    )?;
                }
                let tr_col = if state.is_translation_enabled {
                    spotify_green
                } else {
                    [1.0, 1.0, 1.0, 0xBB as f32 / 255.0]
                };
                let tr_brush = self.make_solid(tr_col)?;
                self.draw_text("A/文", &self.fmt_translate_glyph, exp.translate_btn, &tr_brush);
                if state.is_translation_enabled {
                    self.draw_active_dot(exp.translate_btn.center_x(), exp.translate_btn.bottom() - 2.0, spotify_green)?;
                }

                // 2. Curved S-shape Spotify Shuffle button
                self.draw_icon_hover_circle(exp.shuffle_btn, state.hover == HoverTarget::Shuffle)?;
                let shuf_col = if state.is_shuffle {
                    spotify_green
                } else {
                    [1.0, 1.0, 1.0, 0x96 as f32 / 255.0]
                };
                self.draw_spotify_shuffle_icon(exp.shuffle_btn, shuf_col)?;
                if state.is_shuffle {
                    self.draw_active_dot(exp.shuffle_btn.center_x(), exp.shuffle_btn.bottom() - 2.0, spotify_green)?;
                }

                // 3. Previous button
                self.draw_icon_hover_circle(exp.prev_btn, state.hover == HoverTarget::Prev)?;
                self.draw_prev_icon(exp.prev_btn, [1.0, 1.0, 1.0, 0.94])?;

                // 4. Circular white Play / Pause button (36×36)
                let play_bg = if state.hover == HoverTarget::PlayPause {
                    [1.0, 1.0, 1.0, 1.0]
                } else {
                    [0.96, 0.97, 0.98, 0.98]
                };
                let play_brush = self.make_solid(play_bg)?;
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: exp.play_btn.center_x(),
                            y: exp.play_btn.center_y(),
                        },
                        radiusX: exp.play_btn.w * 0.5,
                        radiusY: exp.play_btn.h * 0.5,
                    },
                    &play_brush,
                );
                let dark_ink = [0x09 as f32 / 255.0, 0x09 as f32 / 255.0, 0x0D as f32 / 255.0, 1.0];
                if state.is_playing {
                    self.draw_pause_icon(exp.play_btn, dark_ink)?;
                } else {
                    self.draw_play_icon(exp.play_btn, dark_ink)?;
                }

                // 5. Next button
                self.draw_icon_hover_circle(exp.next_btn, state.hover == HoverTarget::Next)?;
                self.draw_next_icon(exp.next_btn, [1.0, 1.0, 1.0, 0.94])?;

                // 6. Repeat button
                self.draw_icon_hover_circle(exp.repeat_btn, state.hover == HoverTarget::Repeat)?;
                let rep_col = if state.repeat_mode > 0 {
                    spotify_green
                } else {
                    [1.0, 1.0, 1.0, 0.58]
                };
                self.draw_repeat_icon(exp.repeat_btn, rep_col)?;
                if state.repeat_mode == 2 {
                    let one_brush = self.make_solid(spotify_green)?;
                    self.draw_text("1", &self.fmt_repeat_one, exp.repeat_btn, &one_brush);
                }
                if state.repeat_mode > 0 {
                    self.draw_active_dot(exp.repeat_btn.center_x(), exp.repeat_btn.bottom() - 2.0, spotify_green)?;
                }
            }
            Ok(())
        }

        fn draw_volume_bar(
            &self,
            state: &UiState,
            exp: &crate::ui::layout::ExpandedLayout,
        ) -> windows::core::Result<()> {
            unsafe {
                // Outer pill container
                let bg = self.make_solid([1.0, 1.0, 1.0, 0x1C as f32 / 255.0])?;
                let border = self.make_solid([1.0, 1.0, 1.0, 0x2E as f32 / 255.0])?;
                let rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(exp.vol_bar),
                    radiusX: 17.0,
                    radiusY: 17.0,
                };
                self.rt.FillRoundedRectangle(&rr, &bg);
                self.rt.DrawRoundedRectangle(&rr, &border, 1.0, None);

                // Left minus (-) button
                if state.hover == HoverTarget::VolumeMinus {
                    let hb = self.make_solid([1.0, 1.0, 1.0, 0x24 as f32 / 255.0])?;
                    let hrr = D2D1_ROUNDED_RECT {
                        rect: to_d2d_rect(exp.vol_minus_btn),
                        radiusX: 14.0,
                        radiusY: 14.0,
                    };
                    self.rt.FillRoundedRectangle(&hrr, &hb);
                }
                let stroke_brush = self.make_solid([1.0, 1.0, 1.0, 0xE0 as f32 / 255.0])?;
                let mcx = exp.vol_minus_btn.center_x();
                let mcy = exp.vol_minus_btn.center_y();
                self.rt.DrawLine(
                    D2D_POINT_2F { x: mcx - 5.0, y: mcy },
                    D2D_POINT_2F { x: mcx + 5.0, y: mcy },
                    &stroke_brush,
                    2.0,
                    &self.round_stroke,
                );

                // Right plus (+) button
                if state.hover == HoverTarget::VolumePlus {
                    let hb = self.make_solid([1.0, 1.0, 1.0, 0x24 as f32 / 255.0])?;
                    let hrr = D2D1_ROUNDED_RECT {
                        rect: to_d2d_rect(exp.vol_plus_btn),
                        radiusX: 14.0,
                        radiusY: 14.0,
                    };
                    self.rt.FillRoundedRectangle(&hrr, &hb);
                }
                let pcx = exp.vol_plus_btn.center_x();
                let pcy = exp.vol_plus_btn.center_y();
                self.rt.DrawLine(
                    D2D_POINT_2F { x: pcx - 5.0, y: pcy },
                    D2D_POINT_2F { x: pcx + 5.0, y: pcy },
                    &stroke_brush,
                    2.0,
                    &self.round_stroke,
                );
                self.rt.DrawLine(
                    D2D_POINT_2F { x: pcx, y: pcy - 5.0 },
                    D2D_POINT_2F { x: pcx, y: pcy + 5.0 },
                    &stroke_brush,
                    2.0,
                    &self.round_stroke,
                );

                // Center track groove
                let track = exp.vol_track;
                let groove_y = track.center_y() - 3.0;
                let groove_bg = self.make_solid([1.0, 1.0, 1.0, 0x2E as f32 / 255.0])?;
                let grr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: track.x,
                        top: groove_y,
                        right: track.right(),
                        bottom: groove_y + 6.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                self.rt.FillRoundedRectangle(&grr, &groove_bg);

                // Accent fill up to speaker knob center
                let knob_cx = volume_knob_center_x(track, state.visual_volume);
                let fill_right = knob_cx.clamp(track.x + 3.0, track.right());
                let fill_brush = self.make_solid(rgb_f(state.accent_rgb, 0.92))?;
                let frr = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: track.x,
                        top: groove_y,
                        right: fill_right,
                        bottom: groove_y + 6.0,
                    },
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                self.rt.FillRoundedRectangle(&frr, &fill_brush);

                // Sliding 26×26 circular speaker knob with subtle drop shadow
                let knob_r = VOLUME_KNOB_DIAMETER * 0.5;
                let knob_cy = track.center_y();
                let shadow = self.make_solid([0.0, 0.0, 0.0, 0.30])?;
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: knob_cx,
                            y: knob_cy + 1.5,
                        },
                        radiusX: knob_r + 1.0,
                        radiusY: knob_r + 1.0,
                    },
                    &shadow,
                );
                let knob_fill = if state.hover == HoverTarget::VolumeKnob {
                    [1.0, 1.0, 1.0, 1.0]
                } else {
                    [0xF5 as f32 / 255.0, 0xF7 as f32 / 255.0, 0xFA as f32 / 255.0, 1.0]
                };
                let kb = self.make_solid(knob_fill)?;
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: knob_cx,
                            y: knob_cy,
                        },
                        radiusX: knob_r,
                        radiusY: knob_r,
                    },
                    &kb,
                );

                // Speaker / Muted icon inside knob
                let show_muted = state.is_muted || state.visual_volume <= 0.005;
                self.draw_speaker_icon(knob_cx, knob_cy, show_muted)?;
            }
            Ok(())
        }

        // --- Vector Icon Helpers ---

        fn draw_spotify_shuffle_icon(&self, btn: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            // Exact 16×16 flowing S-curve Spotify Shuffle path from MainWindow.xaml
            let ox = btn.center_x() - 8.0;
            let oy = btn.center_y() - 8.0;
            let pt = |x: f32, y: f32| D2D_POINT_2F { x: ox + x, y: oy + y };

            unsafe {
                let brush = self.make_solid(color)?;

                // Curve 1: bottom-left to top-right smooth S-curve
                let g1: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s1 = g1.Open()?;
                s1.BeginFigure(pt(1.2, 12.2), D2D1_FIGURE_BEGIN_HOLLOW);
                s1.AddLine(pt(3.0, 12.2));
                s1.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(6.2, 12.2),
                    point2: pt(6.8, 3.8),
                    point3: pt(10.4, 3.8),
                });
                s1.AddLine(pt(12.2, 3.8));
                s1.EndFigure(D2D1_FIGURE_END_OPEN);

                // Curve 2: top-left to bottom-right broken cleanly at crossing
                s1.BeginFigure(pt(1.2, 3.8), D2D1_FIGURE_BEGIN_HOLLOW);
                s1.AddLine(pt(3.0, 3.8));
                s1.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(4.5, 3.8),
                    point2: pt(5.3, 4.8),
                    point3: pt(5.9, 6.1),
                });
                s1.EndFigure(D2D1_FIGURE_END_OPEN);

                s1.BeginFigure(pt(7.9, 9.9), D2D1_FIGURE_BEGIN_HOLLOW);
                s1.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(8.5, 11.2),
                    point2: pt(9.3, 12.2),
                    point3: pt(10.4, 12.2),
                });
                s1.AddLine(pt(12.2, 12.2));
                s1.EndFigure(D2D1_FIGURE_END_OPEN);
                s1.Close()?;
                self.rt.DrawGeometry(&g1, &brush, 1.7, &self.round_stroke);

                // Filled arrowheads
                let g2: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s2 = g2.Open()?;
                s2.BeginFigure(pt(11.7, 1.5), D2D1_FIGURE_BEGIN_FILLED);
                s2.AddLine(pt(15.1, 3.8));
                s2.AddLine(pt(11.7, 6.1));
                s2.EndFigure(D2D1_FIGURE_END_CLOSED);

                s2.BeginFigure(pt(11.7, 9.9), D2D1_FIGURE_BEGIN_FILLED);
                s2.AddLine(pt(15.1, 12.2));
                s2.AddLine(pt(11.7, 14.5));
                s2.EndFigure(D2D1_FIGURE_END_CLOSED);
                s2.Close()?;
                self.rt.FillGeometry(&g2, &brush, None);
            }
            Ok(())
        }

        fn draw_prev_icon(&self, btn: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            let cx = btn.center_x();
            let cy = btn.center_y();
            unsafe {
                let brush = self.make_solid(color)?;
                let bar = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx - 6.5,
                        top: cy - 5.5,
                        right: cx - 4.3,
                        bottom: cy + 5.5,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                self.rt.FillRoundedRectangle(&bar, &brush);

                let g: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(D2D_POINT_2F { x: cx - 3.5, y: cy }, D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(D2D_POINT_2F { x: cx + 6.0, y: cy - 5.8 });
                s.AddLine(D2D_POINT_2F { x: cx + 6.0, y: cy + 5.8 });
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                self.rt.FillGeometry(&g, &brush, None);
            }
            Ok(())
        }

        fn draw_next_icon(&self, btn: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            let cx = btn.center_x();
            let cy = btn.center_y();
            unsafe {
                let brush = self.make_solid(color)?;
                let bar = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + 4.3,
                        top: cy - 5.5,
                        right: cx + 6.5,
                        bottom: cy + 5.5,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                };
                self.rt.FillRoundedRectangle(&bar, &brush);

                let g: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(D2D_POINT_2F { x: cx + 3.5, y: cy }, D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(D2D_POINT_2F { x: cx - 6.0, y: cy - 5.8 });
                s.AddLine(D2D_POINT_2F { x: cx - 6.0, y: cy + 5.8 });
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                self.rt.FillGeometry(&g, &brush, None);
            }
            Ok(())
        }

        fn draw_play_icon(&self, btn: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            let cx = btn.center_x() + 1.2;
            let cy = btn.center_y();
            unsafe {
                let brush = self.make_solid(color)?;
                let g: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(D2D_POINT_2F { x: cx - 5.0, y: cy - 6.5 }, D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(D2D_POINT_2F { x: cx + 6.2, y: cy });
                s.AddLine(D2D_POINT_2F { x: cx - 5.0, y: cy + 6.5 });
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                self.rt.FillGeometry(&g, &brush, None);
            }
            Ok(())
        }

        fn draw_pause_icon(&self, btn: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            let cx = btn.center_x();
            let cy = btn.center_y();
            unsafe {
                let brush = self.make_solid(color)?;
                for dx in [-4.8f32, 1.5f32] {
                    let rr = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: cx + dx,
                            top: cy - 6.0,
                            right: cx + dx + 3.3,
                            bottom: cy + 6.0,
                        },
                        radiusX: 1.0,
                        radiusY: 1.0,
                    };
                    self.rt.FillRoundedRectangle(&rr, &brush);
                }
            }
            Ok(())
        }

        fn draw_repeat_icon(&self, btn: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            let cx = btn.center_x();
            let cy = btn.center_y();
            unsafe {
                let brush = self.make_solid(color)?;
                // Top arrow path
                let g: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(D2D_POINT_2F { x: cx - 6.2, y: cy - 0.5 }, D2D1_FIGURE_BEGIN_HOLLOW);
                s.AddLine(D2D_POINT_2F { x: cx - 6.2, y: cy - 3.6 });
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx - 6.2, y: cy - 5.0 },
                    point2: D2D_POINT_2F { x: cx - 5.2, y: cy - 5.2 },
                    point3: D2D_POINT_2F { x: cx - 3.8, y: cy - 5.2 },
                });
                s.AddLine(D2D_POINT_2F { x: cx + 4.5, y: cy - 5.2 });
                s.EndFigure(D2D1_FIGURE_END_OPEN);

                // Bottom arrow path
                s.BeginFigure(D2D_POINT_2F { x: cx + 6.2, y: cy + 0.5 }, D2D1_FIGURE_BEGIN_HOLLOW);
                s.AddLine(D2D_POINT_2F { x: cx + 6.2, y: cy + 3.6 });
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx + 6.2, y: cy + 5.0 },
                    point2: D2D_POINT_2F { x: cx + 5.2, y: cy + 5.2 },
                    point3: D2D_POINT_2F { x: cx + 3.8, y: cy + 5.2 },
                });
                s.AddLine(D2D_POINT_2F { x: cx - 4.5, y: cy + 5.2 });
                s.EndFigure(D2D1_FIGURE_END_OPEN);
                s.Close()?;
                self.rt.DrawGeometry(&g, &brush, 1.65, &self.round_stroke);

                // Arrowheads
                let g2: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s2 = g2.Open()?;
                s2.BeginFigure(D2D_POINT_2F { x: cx + 3.5, y: cy - 7.6 }, D2D1_FIGURE_BEGIN_FILLED);
                s2.AddLine(D2D_POINT_2F { x: cx + 7.2, y: cy - 5.2 });
                s2.AddLine(D2D_POINT_2F { x: cx + 3.5, y: cy - 2.8 });
                s2.EndFigure(D2D1_FIGURE_END_CLOSED);

                s2.BeginFigure(D2D_POINT_2F { x: cx - 3.5, y: cy + 2.8 }, D2D1_FIGURE_BEGIN_FILLED);
                s2.AddLine(D2D_POINT_2F { x: cx - 7.2, y: cy + 5.2 });
                s2.AddLine(D2D_POINT_2F { x: cx - 3.5, y: cy + 7.6 });
                s2.EndFigure(D2D1_FIGURE_END_CLOSED);
                s2.Close()?;
                self.rt.FillGeometry(&g2, &brush, None);
            }
            Ok(())
        }

        fn draw_heart_icon(&self, btn: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            let cx = btn.center_x();
            let cy = btn.center_y();
            unsafe {
                let brush = self.make_solid(color)?;
                let g: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(D2D_POINT_2F { x: cx, y: cy + 6.0 }, D2D1_FIGURE_BEGIN_FILLED);
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx - 8.5, y: cy + 1.0 },
                    point2: D2D_POINT_2F { x: cx - 8.0, y: cy - 6.2 },
                    point3: D2D_POINT_2F { x: cx - 3.2, y: cy - 6.2 },
                });
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx - 1.0, y: cy - 6.2 },
                    point2: D2D_POINT_2F { x: cx, y: cy - 4.2 },
                    point3: D2D_POINT_2F { x: cx, y: cy - 3.6 },
                });
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx, y: cy - 4.2 },
                    point2: D2D_POINT_2F { x: cx + 1.0, y: cy - 6.2 },
                    point3: D2D_POINT_2F { x: cx + 3.2, y: cy - 6.2 },
                });
                s.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx + 8.0, y: cy - 6.2 },
                    point2: D2D_POINT_2F { x: cx + 8.5, y: cy + 1.0 },
                    point3: D2D_POINT_2F { x: cx, y: cy + 6.0 },
                });
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                self.rt.FillGeometry(&g, &brush, None);
            }
            Ok(())
        }

        fn draw_collapse_chevron(&self, btn: RectF) -> windows::core::Result<()> {
            let cx = btn.center_x();
            let cy = btn.center_y();
            unsafe {
                let brush = self.make_solid([1.0, 1.0, 1.0, 0.80])?;
                self.rt.DrawLine(
                    D2D_POINT_2F { x: cx - 4.5, y: cy + 2.0 },
                    D2D_POINT_2F { x: cx, y: cy - 2.5 },
                    &brush,
                    1.8,
                    &self.round_stroke,
                );
                self.rt.DrawLine(
                    D2D_POINT_2F { x: cx, y: cy - 2.5 },
                    D2D_POINT_2F { x: cx + 4.5, y: cy + 2.0 },
                    &brush,
                    1.8,
                    &self.round_stroke,
                );
            }
            Ok(())
        }

        fn draw_music_note_icon(&self, rect: RectF, color: [f32; 4]) -> windows::core::Result<()> {
            let cx = rect.center_x();
            let cy = rect.center_y();
            unsafe {
                let brush = self.make_solid(color)?;
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: cx - 2.5,
                            y: cy + 5.0,
                        },
                        radiusX: 3.4,
                        radiusY: 2.6,
                    },
                    &brush,
                );
                self.rt.DrawLine(
                    D2D_POINT_2F { x: cx + 0.5, y: cy + 4.5 },
                    D2D_POINT_2F { x: cx + 0.5, y: cy - 6.5 },
                    &brush,
                    2.0,
                    &self.round_stroke,
                );
                self.rt.DrawLine(
                    D2D_POINT_2F { x: cx + 0.5, y: cy - 6.5 },
                    D2D_POINT_2F { x: cx + 5.5, y: cy - 4.8 },
                    &brush,
                    2.2,
                    &self.round_stroke,
                );
            }
            Ok(())
        }

        fn draw_speaker_icon(&self, cx: f32, cy: f32, muted: bool) -> windows::core::Result<()> {
            let color = if muted {
                [0xE0 as f32 / 255.0, 0x48 as f32 / 255.0, 0x48 as f32 / 255.0, 1.0]
            } else {
                [0x09 as f32 / 255.0, 0x09 as f32 / 255.0, 0x0D as f32 / 255.0, 1.0]
            };
            unsafe {
                let brush = self.make_solid(color)?;
                // Speaker cone body
                let g: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                let s = g.Open()?;
                s.BeginFigure(D2D_POINT_2F { x: cx - 5.6, y: cy - 2.2 }, D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(D2D_POINT_2F { x: cx - 2.8, y: cy - 2.2 });
                s.AddLine(D2D_POINT_2F { x: cx + 0.5, y: cy - 5.2 });
                s.AddLine(D2D_POINT_2F { x: cx + 0.5, y: cy + 5.2 });
                s.AddLine(D2D_POINT_2F { x: cx - 2.8, y: cy + 2.2 });
                s.AddLine(D2D_POINT_2F { x: cx - 5.6, y: cy + 2.2 });
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                self.rt.FillGeometry(&g, &brush, None);

                if muted {
                    // Red X next to cone
                    self.rt.DrawLine(
                        D2D_POINT_2F { x: cx + 2.5, y: cy - 2.5 },
                        D2D_POINT_2F { x: cx + 6.2, y: cy + 2.5 },
                        &brush,
                        1.7,
                        &self.round_stroke,
                    );
                    self.rt.DrawLine(
                        D2D_POINT_2F { x: cx + 6.2, y: cy - 2.5 },
                        D2D_POINT_2F { x: cx + 2.5, y: cy + 2.5 },
                        &brush,
                        1.7,
                        &self.round_stroke,
                    );
                } else {
                    // Two sound wave arcs
                    let wg: ID2D1PathGeometry = self.d2d_factory.CreatePathGeometry()?;
                    let ws = wg.Open()?;
                    ws.BeginFigure(D2D_POINT_2F { x: cx + 2.4, y: cy - 2.6 }, D2D1_FIGURE_BEGIN_HOLLOW);
                    ws.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F { x: cx + 4.1, y: cy - 1.2 },
                        point2: D2D_POINT_2F { x: cx + 4.1, y: cy + 1.2 },
                        point3: D2D_POINT_2F { x: cx + 2.4, y: cy + 2.6 },
                    });
                    ws.EndFigure(D2D1_FIGURE_END_OPEN);

                    ws.BeginFigure(D2D_POINT_2F { x: cx + 4.2, y: cy - 4.5 }, D2D1_FIGURE_BEGIN_HOLLOW);
                    ws.AddBezier(&D2D1_BEZIER_SEGMENT {
                        point1: D2D_POINT_2F { x: cx + 6.8, y: cy - 2.0 },
                        point2: D2D_POINT_2F { x: cx + 6.8, y: cy + 2.0 },
                        point3: D2D_POINT_2F { x: cx + 4.2, y: cy + 4.5 },
                    });
                    ws.EndFigure(D2D1_FIGURE_END_OPEN);
                    ws.Close()?;
                    self.rt.DrawGeometry(&wg, &brush, 1.4, &self.round_stroke);
                }
            }
            Ok(())
        }

        fn draw_icon_hover_circle(&self, btn: RectF, hovered: bool) -> windows::core::Result<()> {
            if !hovered {
                return Ok(());
            }
            unsafe {
                let brush = self.make_solid([1.0, 1.0, 1.0, 0.14])?;
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F {
                            x: btn.center_x(),
                            y: btn.center_y(),
                        },
                        radiusX: btn.w * 0.5,
                        radiusY: btn.h * 0.5,
                    },
                    &brush,
                );
            }
            Ok(())
        }

        fn draw_active_dot(&self, cx: f32, cy: f32, color: [f32; 4]) -> windows::core::Result<()> {
            unsafe {
                let brush = self.make_solid(color)?;
                self.rt.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: D2D_POINT_2F { x: cx, y: cy },
                        radiusX: 2.0,
                        radiusY: 2.0,
                    },
                    &brush,
                );
            }
            Ok(())
        }

        fn draw_rounded_bitmap(
            &self,
            bmp: &ID2D1Bitmap,
            rect: RectF,
            radius: f32,
        ) -> windows::core::Result<()> {
            unsafe {
                let rr = D2D1_ROUNDED_RECT {
                    rect: to_d2d_rect(rect),
                    radiusX: radius,
                    radiusY: radius,
                };
                let geom = self.d2d_factory.CreateRoundedRectangleGeometry(&rr)?;
                let mask: ID2D1Geometry = geom.cast()?;
                push_layer_with_mask(&self.rt, to_d2d_rect(rect), Some(mask), 1.0);
                self.rt.DrawBitmap(
                    bmp,
                    Some(&to_d2d_rect(rect)),
                    1.0,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
                self.rt.PopLayer();
            }
            Ok(())
        }

        fn draw_text(
            &self,
            text: &str,
            format: &IDWriteTextFormat,
            rect: RectF,
            brush: &ID2D1SolidColorBrush,
        ) {
            let wide: Vec<u16> = text.encode_utf16().collect();
            if wide.is_empty() {
                return;
            }
            let d2d_rect = to_d2d_rect(rect);
            let brush_ref: &ID2D1Brush = brush.into();
            unsafe {
                self.rt.DrawText(
                    &wide,
                    format,
                    &d2d_rect,
                    brush_ref,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                );
            }
        }

        fn make_solid(&self, rgba: [f32; 4]) -> windows::core::Result<ID2D1SolidColorBrush> {
            unsafe {
                self.rt.CreateSolidColorBrush(
                    &D2D1_COLOR_F {
                        r: rgba[0],
                        g: rgba[1],
                        b: rgba[2],
                        a: rgba[3],
                    },
                    None,
                )
            }
        }

        fn make_linear_gradient(
            &self,
            x0: f32,
            y0: f32,
            x1: f32,
            y1: f32,
            c0: [f32; 4],
            c1: [f32; 4],
        ) -> windows::core::Result<ID2D1LinearGradientBrush> {
            unsafe {
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: c0[0],
                            g: c0[1],
                            b: c0[2],
                            a: c0[3],
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: c1[0],
                            g: c1[1],
                            b: c1[2],
                            a: c1[3],
                        },
                    },
                ];
                let coll = self
                    .rt
                    .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: x0, y: y0 },
                    endPoint: D2D_POINT_2F { x: x1, y: y1 },
                };
                self.rt.CreateLinearGradientBrush(&props, None, &coll)
            }
        }

        fn make_radial_gradient(
            &self,
            cx: f32,
            cy: f32,
            rx: f32,
            ry: f32,
            c0: [f32; 4],
            c1: [f32; 4],
        ) -> windows::core::Result<ID2D1RadialGradientBrush> {
            unsafe {
                let stops = [
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: D2D1_COLOR_F {
                            r: c0[0],
                            g: c0[1],
                            b: c0[2],
                            a: c0[3],
                        },
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: D2D1_COLOR_F {
                            r: c1[0],
                            g: c1[1],
                            b: c1[2],
                            a: c1[3],
                        },
                    },
                ];
                let coll = self
                    .rt
                    .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
                let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center: D2D_POINT_2F { x: cx, y: cy },
                    gradientOriginOffset: D2D_POINT_2F { x: 0.0, y: 0.0 },
                    radiusX: rx,
                    radiusY: ry,
                };
                self.rt.CreateRadialGradientBrush(&props, None, &coll)
            }
        }
    }

    fn make_text_format(
        factory: &IDWriteFactory,
        size: f32,
        weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
        h_align: windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT,
        v_align: windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT,
        wrap: bool,
        ellipsis: bool,
    ) -> windows::core::Result<IDWriteTextFormat> {
        unsafe {
            let fmt = factory.CreateTextFormat(
                FONT_PRIMARY,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            fmt.SetTextAlignment(h_align)?;
            fmt.SetParagraphAlignment(v_align)?;
            fmt.SetWordWrapping(if wrap {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            if ellipsis {
                let sign = factory.CreateEllipsisTrimmingSign(&fmt)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    delimiter: 0,
                    delimiterCount: 0,
                };
                fmt.SetTrimming(&trimming, &sign)?;
            }
            Ok(fmt)
        }
    }

    fn identity_matrix() -> Matrix3x2 {
        Matrix3x2 {
            M11: 1.0,
            M12: 0.0,
            M21: 0.0,
            M22: 1.0,
            M31: 0.0,
            M32: 0.0,
        }
    }

    /// Pushes a D2D1 layer and drops the temporary `ManuallyDrop` COM refs immediately after
    /// Direct2D has captured them, preventing per-frame COM leaks.
    unsafe fn push_layer_with_mask(
        rt: &ID2D1DCRenderTarget,
        bounds: D2D_RECT_F,
        mask: Option<ID2D1Geometry>,
        opacity: f32,
    ) {
        let mut params = D2D1_LAYER_PARAMETERS {
            contentBounds: bounds,
            geometricMask: ManuallyDrop::new(mask),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: identity_matrix(),
            opacity,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        rt.PushLayer(&params, None);
        ManuallyDrop::drop(&mut params.geometricMask);
        ManuallyDrop::drop(&mut params.opacityBrush);
    }

    fn to_d2d_rect(r: RectF) -> D2D_RECT_F {
        D2D_RECT_F {
            left: r.x,
            top: r.y,
            right: r.right(),
            bottom: r.bottom(),
        }
    }

    fn rgb_f(rgb: (u8, u8, u8), alpha: f32) -> [f32; 4] {
        [
            rgb.0 as f32 / 255.0,
            rgb.1 as f32 / 255.0,
            rgb.2 as f32 / 255.0,
            alpha,
        ]
    }
}

#[cfg(windows)]
pub use imp::IslandRenderer;
