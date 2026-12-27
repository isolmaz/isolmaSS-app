//! Bounded, UI-thread-local GDI resources shared by previews, output and controls.
use std::cell::RefCell;
use windows::Win32::Foundation::{COLORREF, SIZE};
use windows::Win32::Graphics::Gdi::*;
use windows::core::PCWSTR;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Key {
    /// (face, pixel height, weight): the face keeps the Segoe UI text cache
    /// and the Segoe Fluent Icons glyph cache as distinct entries.
    Font(&'static str, i32, i32),
    Pen(i32, i32, u32),
    Brush(u32),
}
/// How many objects a thread keeps.
const CACHED_OBJECTS: usize = 48;
/// The objects of a thread, the one used last at the end.
struct Cache(Vec<(Key, HGDIOBJ)>);
impl Drop for Cache {
    fn drop(&mut self) {
        for (_, object) in self.0.drain(..) {
            unsafe {
                let _ = DeleteObject(object);
            }
        }
    }
}
/// Text, its font as (size, weight), and the measured size.
type TextMetrics = Vec<(String, (i32, i32), (i32, i32))>;
thread_local! { static METRICS: RefCell<TextMetrics> = const { RefCell::new(Vec::new()) }; }
thread_local! { static CACHE: RefCell<Cache> = const { RefCell::new(Cache(Vec::new())) }; }
thread_local! { static LOGGED_FAILURES: RefCell<Vec<Key>> = const { RefCell::new(Vec::new()) }; }

/// UTF-16 of the line being drawn or measured, and its per-unit extents while caret stops
/// are measured. Kept between calls so drawing and measuring text do not allocate.
#[derive(Default)]
struct LineScratch {
    wide: Vec<u16>,
    partial: Vec<i32>,
}
impl LineScratch {
    const EMPTY: Self = Self {
        wide: Vec::new(),
        partial: Vec::new(),
    };

    fn load(&mut self, line: &str) {
        self.wide.clear();
        self.wide.extend(line.encode_utf16());
    }
}
thread_local! { static LINE: RefCell<LineScratch> = const { RefCell::new(LineScratch::EMPTY) }; }
thread_local! { static STOPS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) }; }

/// Runs `action` on the buffer in `slot`. The buffer is moved out meanwhile, so a nested use
/// of the same slot gets an empty buffer instead of aliasing this one.
fn with_taken<V: Default, T>(
    slot: &'static std::thread::LocalKey<RefCell<V>>,
    action: impl FnOnce(&mut V) -> T,
) -> T {
    let mut value = slot.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    let result = action(&mut value);
    slot.with(|cell| *cell.borrow_mut() = value);
    result
}

/// Records a GDI creation failure once per object key so the paint loop cannot
/// flood the bounded diagnostic log, while the failure stays observable.
fn note_create_failure(key: Key) {
    LOGGED_FAILURES.with(|seen| {
        let mut seen = seen.borrow_mut();
        if seen.len() < 64 && !seen.contains(&key) {
            seen.push(key);
            // Consoleless app: go through the rotating diagnostic log, not stderr.
            crate::diagnostics::record(
                "gdi",
                &format!("GDI object creation failed for {key:?}; using stock fallback"),
            );
        }
    });
}

/// Stock stand-ins for failed creations: visibly degraded (black strokes, white
/// fills, system font) instead of a silent no-op, and never cached or deleted.
fn stock_fallback(key: Key) -> HGDIOBJ {
    unsafe {
        match key {
            Key::Font(..) => GetStockObject(SYSTEM_FONT),
            Key::Pen(..) => GetStockObject(BLACK_PEN),
            Key::Brush(..) => GetStockObject(WHITE_BRUSH),
        }
    }
}

fn with_object<T>(
    hdc: HDC,
    key: Key,
    create: impl FnOnce() -> HGDIOBJ,
    action: impl FnOnce() -> T,
) -> T {
    let object = CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(index) = cache.0.iter().rposition(|(existing, _)| *existing == key) {
            let entry = cache.0.remove(index);
            cache.0.push(entry);
            return entry.1;
        }
        let object = create();
        if !object.is_invalid() {
            if cache.0.len() == CACHED_OBJECTS {
                // Unused the longest, so no enclosing call still has it selected.
                let (_, oldest) = cache.0.remove(0);
                unsafe {
                    let _ = DeleteObject(oldest);
                }
            }
            cache.0.push((key, object));
        }
        object
    });
    // A failed creation must never be selected: substitute a stock object for
    // this draw only (the next call retries the real creation) and log it.
    let object = if object.is_invalid() {
        note_create_failure(key);
        stock_fallback(key)
    } else {
        object
    };
    struct Selection {
        hdc: HDC,
        previous: HGDIOBJ,
    }
    impl Drop for Selection {
        fn drop(&mut self) {
            // A failed selection returned an invalid handle and left the DC unchanged.
            select_if_valid(self.hdc, self.previous);
        }
    }
    let previous = select_if_valid(hdc, object);
    let _selection = Selection { hdc, previous };
    action()
}

/// Selects `object` into `hdc` and returns the previous selection. Never hands an
/// invalid handle (failed creation or failed stock fallback) to SelectObject:
/// the selection is skipped, the DC stays untouched and the result is invalid.
fn select_if_valid(hdc: HDC, object: HGDIOBJ) -> HGDIOBJ {
    if object.is_invalid() {
        return HGDIOBJ::default();
    }
    unsafe { SelectObject(hdc, object) }
}

/// Windows 11 ships Segoe Fluent Icons; Windows 10 ships Segoe MDL2 Assets with the
/// same E-range codepoints. GDI never substitutes one for the other, so the
/// installed face is chosen once.
fn icon_face() -> &'static str {
    use std::sync::LazyLock;
    static FACE: LazyLock<&'static str> = LazyLock::new(|| {
        const FLUENT: &str = "Segoe Fluent Icons";
        const MDL2: &str = "Segoe MDL2 Assets";
        crate::theme::pick_face(FLUENT, MDL2, crate::theme::face_installed)
    });
    *FACE
}

pub fn with_font<T>(hdc: HDC, height: i32, weight: i32, action: impl FnOnce() -> T) -> T {
    with_font_face(hdc, crate::theme::ui_face(), height, weight, action)
}

/// Like [`with_font`], but for an arbitrary typeface — e.g.
/// `"Segoe Fluent Icons"` for toolbar glyphs. Fonts are cached per
/// `(face, height, weight)` so both faces coexist in the same cache.
pub fn with_font_face<T>(
    hdc: HDC,
    face: &'static str,
    height: i32,
    weight: i32,
    action: impl FnOnce() -> T,
) -> T {
    with_object(
        hdc,
        Key::Font(face, height, weight),
        || unsafe {
            // The wide conversion allocates only on a cache miss; the created
            // HFONT is then reused for every later draw with this face.
            let wide: Vec<u16> = face.encode_utf16().chain(Some(0)).collect();
            HGDIOBJ(
                CreateFontW(
                    height,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET.0 as u32,
                    OUT_DEFAULT_PRECIS.0 as u32,
                    CLIP_DEFAULT_PRECIS.0 as u32,
                    // Icon glyphs use grayscale anti-aliasing like the shell:
                    // ClearType's colour fringes show around thin outlines.
                    if face == icon_face() {
                        ANTIALIASED_QUALITY.0 as u32
                    } else {
                        CLEARTYPE_QUALITY.0 as u32
                    },
                    DEFAULT_PITCH.0 as u32,
                    PCWSTR(wide.as_ptr()),
                )
                .0,
            )
        },
        action,
    )
}

pub fn with_pen<T>(
    hdc: HDC,
    style: PEN_STYLE,
    width: i32,
    color: COLORREF,
    action: impl FnOnce() -> T,
) -> T {
    with_object(
        hdc,
        Key::Pen(style.0, width, color.0),
        || unsafe { HGDIOBJ(CreatePen(style, width, color).0) },
        action,
    )
}

pub fn with_brush<T>(hdc: HDC, color: COLORREF, action: impl FnOnce() -> T) -> T {
    with_object(
        hdc,
        Key::Brush(color.0),
        || unsafe { HGDIOBJ(CreateSolidBrush(color).0) },
        action,
    )
}

/// Size of `text` in the annotation font: the width of its widest line and the height of
/// all its lines. Lines are separated by `\n`; the empty text is one empty line.
pub fn measure_text(text: &str, font_size: i32) -> (i32, i32) {
    measure(text, font_size, 700)
}

/// Width [`label`] needs to draw `text` at `size` without cutting it.
pub fn label_width(text: &str, size: i32) -> i32 {
    measure(text, -size.max(1), LABEL_WEIGHT).0
}

fn measure(text: &str, font_size: i32, weight: i32) -> (i32, i32) {
    if let Some(size) = METRICS.with(|cache| {
        cache
            .borrow()
            .iter()
            .find(|(value, font, _)| value == text && *font == (font_size, weight))
            .map(|(_, _, result)| *result)
    }) {
        return size;
    }
    let lines = text.split('\n').count() as i32;
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return (font_size.max(1), font_size.max(1).saturating_mul(lines));
    }
    // Widest line and tallest line; every line is drawn in the same font.
    let mut size = SIZE::default();
    let measured_ok = with_taken(&LINE, |scratch| {
        with_font(dc, font_size, weight, || unsafe {
            let mut measured = true;
            for line in text.split('\n') {
                scratch.load(line);
                let mut extent = SIZE::default();
                measured &= GetTextExtentPoint32W(dc, &scratch.wide, &mut extent).as_bool();
                size.cx = size.cx.max(extent.cx);
                size.cy = size.cy.max(extent.cy);
            }
            measured
        })
    });
    unsafe {
        let _ = DeleteDC(dc);
    }
    let measured = (
        size.cx.max(1),
        size.cy.max(font_size.max(1)).saturating_mul(lines),
    );
    // Bounded and session-local: never retain large user text or grow with every caret move.
    // Only a real measurement enters the cache; after a failed
    // GetTextExtentPoint32W a later successful measurement can still replace
    // the fallback for this string.
    if measured_ok && text.len() <= 1024 {
        METRICS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if cache.len() == 32 {
                cache.remove(0);
            }
            cache.push((text.to_owned(), (font_size, weight), measured));
        });
    }
    measured
}

/// Size of `text` in the font [`ui_text`] draws with (body size, regular
/// weight) at 96 DPI, for laying out controls in design pixels.
pub fn measure_ui_text(text: &str) -> (i32, i32) {
    let body = crate::theme::FONT_BODY_PX;
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return (body, body);
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut size = SIZE::default();
    with_font(dc, -body, 400, || unsafe {
        let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
    });
    unsafe {
        let _ = DeleteDC(dc);
    }
    (size.cx, size.cy)
}

/// Distance between the tops of two consecutive lines of annotation text.
pub fn line_height(font_size: i32) -> i32 {
    measure_text("", font_size).1
}

/// Draws `text` left-aligned from `pos`, one line per `\n`.
pub fn text(hdc: HDC, pos: (i32, i32), text: &str, font_size: i32, color: COLORREF) {
    let pitch = if text.contains('\n') {
        line_height(font_size)
    } else {
        0
    };
    with_taken(&LINE, |scratch| {
        with_font(hdc, font_size, 700, || unsafe {
            let _ = SetTextColor(hdc, color);
            let _ = SetBkMode(hdc, TRANSPARENT);
            for (index, line) in text.split('\n').enumerate() {
                scratch.load(line);
                let _ = TextOutW(hdc, pos.0, pos.1 + index as i32 * pitch, &scratch.wide);
            }
        })
    });
}

/// Measures the horizontal position of every character boundary of `text` in one pass (one
/// device context, one font selection, one GDI call per line) and hands them to `action`.
/// `stops[n]` is the distance from the start of its line to the boundary before character
/// `n` of `text`, line breaks counted as characters: it is 0 at the start of every line
/// and, at the end of a line, the width of that line.
pub fn with_caret_stops<T>(text: &str, font_size: i32, action: impl FnOnce(&[i32]) -> T) -> T {
    with_taken(&STOPS, |stops| {
        fill_caret_stops(text, font_size, stops);
        action(stops.as_slice())
    })
}

/// The stops of [`with_caret_stops`]. Not generic, so every caller shares one copy of it.
fn fill_caret_stops(text: &str, font_size: i32, stops: &mut Vec<i32>) {
    stops.clear();
    if !measure_caret_stops(text, font_size, stops) {
        // The fallback of `measure_text`: every non-empty prefix is one font size wide.
        stops.clear();
        for line in text.split('\n') {
            stops.push(0);
            stops.extend(std::iter::repeat_n(font_size.max(1), line.chars().count()));
        }
    }
}

/// Fills `stops` as [`with_caret_stops`] describes; false when GDI could not measure.
fn measure_caret_stops(text: &str, font_size: i32, stops: &mut Vec<i32>) -> bool {
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return false;
    }
    let measured = with_taken(&LINE, |scratch| {
        with_font(dc, font_size, 700, || unsafe {
            let mut measured = true;
            for line in text.split('\n') {
                stops.push(0);
                scratch.load(line);
                if scratch.wide.is_empty() {
                    continue;
                }
                scratch.partial.clear();
                scratch.partial.resize(scratch.wide.len(), 0);
                let mut extent = SIZE::default();
                measured &= GetTextExtentExPointW(
                    dc,
                    PCWSTR(scratch.wide.as_ptr()),
                    scratch.wide.len() as i32,
                    0,
                    None,
                    Some(scratch.partial.as_mut_ptr()),
                    &mut extent,
                )
                .as_bool();
                // `partial` is indexed by UTF-16 unit; a boundary sits after the whole character.
                let mut units = 0;
                for ch in line.chars() {
                    units += ch.len_utf16();
                    stops.push(scratch.partial[units - 1]);
                }
            }
            measured
        })
    });
    unsafe {
        let _ = DeleteDC(dc);
    }
    measured
}

pub fn clear_text_metrics() {
    METRICS.with(|cache| cache.borrow_mut().clear());
}

/// Fills and outlines a rounded rectangle (`radius` is the corner ellipse
/// diameter, as with GDI `RoundRect`). GDI+ draws it anti-aliased so small
/// shapes — switches, check boxes, swatches, toolbar pills — stay smooth at
/// every scale; plain GDI remains the fallback if GDI+ is unavailable.
pub fn rounded(
    hdc: HDC,
    rect: crate::capture::Rect,
    radius: i32,
    fill: COLORREF,
    border: COLORREF,
) {
    if smooth_rounded(hdc, rect, radius, fill, border) {
        return;
    }
    with_brush(hdc, fill, || {
        with_pen(hdc, PS_SOLID, 1, border, || unsafe {
            let _ = RoundRect(
                hdc,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                radius,
                radius,
            );
        })
    });
}

/// Fills all of `rect` with one `color`; `diameter` is that of its corners. [`rounded`] without a
/// border of another color ends half a pixel inside `rect`.
pub fn solid(hdc: HDC, rect: crate::capture::Rect, diameter: i32, color: COLORREF) {
    if !smooth_solid(hdc, rect, diameter, color) {
        rounded(hdc, rect, diameter, color, color);
    }
}

/// Translucent black layers (rectangle, corner diameter, alpha) that form the soft
/// flyout shadow under `rect`: each is wider, lower and fainter than the one before.
fn elevation_layers(
    rect: crate::capture::Rect,
    radius_px: i32,
    dpi: u32,
) -> [(crate::capture::Rect, i32, u8); 4] {
    // (offset down, growth, alpha), the offset and growth in 96-DPI pixels.
    const STEPS: [(i32, i32, u8); 4] = [(1, 1, 0x1c), (2, 2, 0x12), (4, 4, 0x0a), (8, 6, 0x05)];
    STEPS.map(|(offset, grow, alpha)| {
        let offset = scaled(offset, dpi).max(1);
        let grow = scaled(grow, dpi).max(1);
        let layer = crate::capture::Rect::new(
            rect.left - grow,
            rect.top - grow + offset,
            rect.right + grow,
            rect.bottom + grow + offset,
        );
        (layer, (radius_px + grow) * 2, alpha)
    })
}

/// The area that a panel at `rect` and the shadow [`elevation`] draws under it cover.
pub(crate) fn elevation_extent(rect: crate::capture::Rect, dpi: u32) -> crate::capture::Rect {
    // The radius only rounds the corners of the layers.
    elevation_layers(rect, 0, dpi)
        .into_iter()
        .fold(rect, |extent, (layer, _, _)| extent.union(&layer))
}

/// Fluent flyout elevation: a soft shadow under a floating panel, drawn before the
/// panel itself. `radius_px` is the panel's visible corner radius in device pixels.
/// GDI cannot blend, so without GDI+ the panel is simply drawn without a shadow.
/// Meant for small chrome rectangles only: the layers are filled in one GDI+ session
/// (one graphics, brush and path for all of them) and cost about four small fills.
pub(crate) fn elevation(hdc: HDC, rect: crate::capture::Rect, radius_px: i32, dpi: u32) {
    use windows::Win32::Graphics::GdiPlus::*;
    unsafe {
        let mut graphics = std::ptr::null_mut();
        if !gdiplus_ready() || GdipCreateFromHDC(hdc, &mut graphics) != Ok {
            return;
        }
        // The layers are faint and soft, so the cheaper anti-aliasing mode is enough.
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        let mut path = std::ptr::null_mut();
        let mut brush = std::ptr::null_mut();
        // A failed creation leaves a null path or brush, which every call below rejects
        // with an error status instead of drawing.
        GdipCreatePath(FillModeAlternate, &mut path);
        GdipCreateSolidFill(0, &mut brush);
        for (layer, diameter, alpha) in elevation_layers(rect, radius_px, dpi) {
            GdipResetPath(path);
            add_rounded_outline(path, layer, diameter);
            // Black at `alpha`: 0xAA000000.
            GdipSetSolidFillColor(brush, u32::from(alpha) << 24);
            GdipFillPath(graphics, brush.cast(), path);
        }
        if !brush.is_null() {
            GdipDeleteBrush(brush.cast());
        }
        if !path.is_null() {
            GdipDeletePath(path);
        }
        GdipDeleteGraphics(graphics);
    }
}

/// Adds the outline of `rect` with corner `radius` (a diameter, as in `RoundRect`) to
/// `path`, inside [left, right) × [top, bottom).
///
/// # Safety
/// `path` must be a valid GDI+ path.
unsafe fn add_rounded_outline(
    path: *mut windows::Win32::Graphics::GdiPlus::GpPath,
    rect: crate::capture::Rect,
    radius: i32,
) {
    let x = rect.left as f32 + 0.5;
    let y = rect.top as f32 + 0.5;
    let w = (rect.right - rect.left) as f32 - 1.0;
    let h = (rect.bottom - rect.top) as f32 - 1.0;
    unsafe { add_rounded(path, (x, y, w, h), radius) }
}

/// Adds the rectangle (left, top, width, height) with corners of this `diameter` to `path`.
///
/// # Safety
/// `path` must be a valid GDI+ path.
unsafe fn add_rounded(
    path: *mut windows::Win32::Graphics::GdiPlus::GpPath,
    (x, y, w, h): (f32, f32, f32, f32),
    diameter: i32,
) {
    use windows::Win32::Graphics::GdiPlus::*;
    let d = (diameter as f32).clamp(0.0, w.min(h));
    unsafe {
        if d < 1.0 {
            GdipAddPathRectangle(path, x, y, w, h);
        } else {
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
    }
}

/// Starts GDI+ for the process; `false` (recorded in the diagnostic log) when GDI+
/// refuses `version`.
fn start_gdiplus(version: u32) -> bool {
    use windows::Win32::Graphics::GdiPlus::{GdiplusStartup, GdiplusStartupInput, Ok};
    let input = GdiplusStartupInput {
        GdiplusVersion: version,
        ..Default::default()
    };
    let mut token = 0usize;
    // The token lives for the whole process; GDI+ is torn down with it.
    let status = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
    if status != Ok {
        crate::diagnostics::record("drawing", &format!("GDI+ unavailable: {}", status.0));
    }
    status == Ok
}

pub(crate) fn gdiplus_ready() -> bool {
    use std::sync::LazyLock;
    static READY: LazyLock<bool> = LazyLock::new(|| start_gdiplus(1));
    *READY
}

fn argb(color: COLORREF) -> u32 {
    let r = color.0 & 0xff;
    let g = (color.0 >> 8) & 0xff;
    let b = (color.0 >> 16) & 0xff;
    0xff00_0000 | (r << 16) | (g << 8) | b
}

fn smooth_rounded(
    hdc: HDC,
    rect: crate::capture::Rect,
    radius: i32,
    fill: COLORREF,
    border: COLORREF,
) -> bool {
    use windows::Win32::Graphics::GdiPlus::*;
    if !gdiplus_ready() || rect.right - rect.left < 2 || rect.bottom - rect.top < 2 {
        return false;
    }
    unsafe {
        let mut graphics = std::ptr::null_mut();
        if GdipCreateFromHDC(hdc, &mut graphics) != Ok {
            return false;
        }
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias8x8);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        let mut path = std::ptr::null_mut();
        // A failed creation leaves a null path, which every call below rejects with an
        // error status instead of drawing; `drawn` then stays false for the GDI fallback.
        let created = GdipCreatePath(FillModeAlternate, &mut path) == Ok;
        let mut drawn = false;
        add_rounded_outline(path, rect, radius);
        let mut brush = std::ptr::null_mut();
        if GdipCreateSolidFill(argb(fill), &mut brush) == Ok {
            GdipFillPath(graphics, brush.cast(), path);
            GdipDeleteBrush(brush.cast());
            drawn = created;
        }
        if border != fill {
            let mut pen = std::ptr::null_mut();
            if GdipCreatePen1(argb(border), 1.0, UnitPixel, &mut pen) == Ok {
                GdipDrawPath(graphics, pen, path);
                GdipDeletePen(pen);
            }
        }
        GdipDeletePath(path);
        GdipDeleteGraphics(graphics);
        drawn
    }
}

fn smooth_solid(hdc: HDC, rect: crate::capture::Rect, diameter: i32, color: COLORREF) -> bool {
    use windows::Win32::Graphics::GdiPlus::*;
    let bounds = (
        rect.left as f32,
        rect.top as f32,
        (rect.right - rect.left) as f32,
        (rect.bottom - rect.top) as f32,
    );
    unsafe {
        let mut graphics = std::ptr::null_mut();
        if !gdiplus_ready() || GdipCreateFromHDC(hdc, &mut graphics) != Ok {
            return false;
        }
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias8x8);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        // What cannot be created stays null; the calls below then fail without drawing.
        let mut path = std::ptr::null_mut();
        GdipCreatePath(FillModeAlternate, &mut path);
        add_rounded(path, bounds, diameter);
        // By itself, GDI+ draws a curve as chords that run up to a quarter of a pixel inside it.
        GdipFlattenPath(path, std::ptr::null_mut(), 1.0 / 32.0);
        let mut brush = std::ptr::null_mut();
        GdipCreateSolidFill(argb(color), &mut brush);
        let drawn = GdipFillPath(graphics, brush.cast(), path) == Ok;
        GdipDeleteBrush(brush.cast());
        GdipDeletePath(path);
        GdipDeleteGraphics(graphics);
        drawn
    }
}

/// Strokes a rounded outline `width` px thick that lies entirely inside
/// `frame`; `diameter` is the corner diameter of `frame`'s outer edge.
fn stroke_frame(
    hdc: HDC,
    frame: windows::Win32::Foundation::RECT,
    diameter: i32,
    width: i32,
    color: COLORREF,
) {
    if smooth_stroke(hdc, frame, diameter, width, color) {
        return;
    }
    unsafe {
        // PS_INSIDEFRAME keeps the wide pen inside the bounding rectangle.
        let previous = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        with_pen(hdc, PS_INSIDEFRAME, width, color, || {
            let _ = RoundRect(
                hdc,
                frame.left,
                frame.top,
                frame.right,
                frame.bottom,
                diameter,
                diameter,
            );
        });
        SelectObject(hdc, previous);
    }
}

fn smooth_stroke(
    hdc: HDC,
    frame: windows::Win32::Foundation::RECT,
    diameter: i32,
    width: i32,
    color: COLORREF,
) -> bool {
    use windows::Win32::Graphics::GdiPlus::*;
    if !gdiplus_ready()
        || frame.right - frame.left <= 2 * width
        || frame.bottom - frame.top <= 2 * width
    {
        return false;
    }
    unsafe {
        let mut graphics = std::ptr::null_mut();
        if GdipCreateFromHDC(hdc, &mut graphics) != Ok {
            return false;
        }
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias8x8);
        GdipSetPixelOffsetMode(graphics, PixelOffsetModeHalf);
        // A failed creation leaves a null path or pen, which every call below rejects with an
        // error status instead of drawing; false then asks for the GDI fallback.
        let mut path = std::ptr::null_mut();
        let has_path = GdipCreatePath(FillModeAlternate, &mut path) == Ok;
        let mut pen = std::ptr::null_mut();
        let has_pen = GdipCreatePen1(argb(color), width as f32, UnitPixel, &mut pen) == Ok;
        // The pen is centred on the path, so the path runs half a stroke
        // inside the frame.
        let half = width as f32 / 2.0;
        let x = frame.left as f32 + half;
        let y = frame.top as f32 + half;
        let w = (frame.right - frame.left) as f32 - width as f32;
        let h = (frame.bottom - frame.top) as f32 - width as f32;
        let d = (diameter as f32 - width as f32).clamp(0.0, w.min(h));
        if d < 1.0 {
            GdipAddPathRectangle(path, x, y, w, h);
        } else {
            GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        GdipDrawPath(graphics, pen, path);
        GdipDeletePen(pen);
        GdipDeletePath(path);
        GdipDeleteGraphics(graphics);
        has_path && has_pen
    }
}

/// Weight of [`label`] text, drawn and measured.
const LABEL_WEIGHT: i32 = 600;

pub fn label(
    hdc: HDC,
    rect: crate::capture::Rect,
    text: &str,
    size: i32,
    color: COLORREF,
    centered: bool,
) {
    with_font(hdc, -size.max(1), LABEL_WEIGHT, || unsafe {
        let _ = SetTextColor(hdc, color);
        let _ = SetBkMode(hdc, TRANSPARENT);
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return;
        }
        let mut bounds = windows::Win32::Foundation::RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
        let _ = DrawTextW(
            hdc,
            &mut wide,
            &mut bounds,
            DT_SINGLELINE
                | DT_VCENTER
                | DT_NOPREFIX
                | DT_END_ELLIPSIS
                | if centered { DT_CENTER } else { DT_LEFT },
        );
    });
}

/// Draws one icon-font glyph (a single UTF-16 PUA codepoint) inside `rect`,
/// using the same layout rules as [`label`]. The chosen E-range codepoints
/// exist in both Segoe Fluent Icons and Segoe MDL2 Assets (see [`icon_face`]).
pub fn icon(
    hdc: HDC,
    rect: crate::capture::Rect,
    codepoint: u16,
    size_px: i32,
    color: COLORREF,
    center: bool,
) {
    with_font_face(hdc, icon_face(), -size_px.max(1), 400, || unsafe {
        let _ = SetTextColor(hdc, color);
        let _ = SetBkMode(hdc, TRANSPARENT);
        let mut wide = [codepoint];
        let mut bounds = windows::Win32::Foundation::RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
        let _ = DrawTextW(
            hdc,
            &mut wide,
            &mut bounds,
            DT_SINGLELINE
                | DT_VCENTER
                | DT_NOPREFIX
                | DT_END_ELLIPSIS
                | if center { DT_CENTER } else { DT_LEFT },
        );
    });
}

/// Interaction state of an owner-drawn Windows 11 control.
#[derive(Clone, Copy, Default)]
pub struct Look {
    pub primary: bool,
    pub selected: bool,
    pub disabled: bool,
    pub hot: bool,
    pub pressed: bool,
    /// Keyboard focus while keyboard cues are shown (not after a mouse click).
    pub focus: bool,
}

impl Look {
    /// Reads the state flags of an `NM_CUSTOMDRAW` paint request.
    pub fn from_custom_draw(draw: &windows::Win32::UI::Controls::NMCUSTOMDRAW) -> Self {
        use windows::Win32::UI::Controls::*;
        let state = draw.uItemState;
        let checked = unsafe {
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                draw.hdr.hwndFrom,
                windows::Win32::UI::WindowsAndMessaging::BM_GETCHECK,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            )
            .0
        } == BST_CHECKED.0 as isize;
        Self {
            primary: false,
            selected: checked,
            disabled: state.contains(CDIS_DISABLED),
            hot: state.contains(CDIS_HOT),
            pressed: state.contains(CDIS_SELECTED),
            focus: state.contains(CDIS_FOCUS) && state.contains(CDIS_SHOWKEYBOARDCUES),
        }
    }
}

fn scaled(value: i32, dpi: u32) -> i32 {
    value * dpi as i32 / 96
}

/// Corner diameter in device pixels for a visible corner `radius` given in
/// 96-DPI pixels: the unit [`rounded`] takes.
pub fn corner_diameter(radius: i32, dpi: u32) -> i32 {
    scaled(radius * 2, dpi)
}

/// Horizontal placement of single-line text inside its rectangle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

impl Align {
    fn format(self) -> DRAW_TEXT_FORMAT {
        match self {
            Align::Left => DT_LEFT,
            Align::Center => DT_CENTER,
            Align::Right => DT_RIGHT,
        }
    }
}

/// Size in 96-DPI pixels and weight of UI text.
pub type TextStyle = (i32, i32);

const BODY: TextStyle = (crate::theme::FONT_BODY_PX, 400);

/// Draws single-line UI text in the body font.
pub fn ui_text(
    hdc: HDC,
    text: &mut [u16],
    rect: &mut windows::Win32::Foundation::RECT,
    dpi: u32,
    color: COLORREF,
    align: Align,
) {
    sized_text(hdc, text, rect, dpi, BODY, color, align);
}

/// [`ui_text`] in another size or weight.
pub fn sized_text(
    hdc: HDC,
    text: &mut [u16],
    rect: &mut windows::Win32::Foundation::RECT,
    dpi: u32,
    (size, weight): TextStyle,
    color: COLORREF,
    align: Align,
) {
    // An empty slice carries a dangling pointer that DrawTextW dereferences.
    if text.is_empty() {
        return;
    }
    with_font(hdc, -scaled(size, dpi), weight, || unsafe {
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, color);
        let _ = DrawTextW(
            hdc,
            text,
            rect,
            DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | align.format(),
        );
    });
}

/// The width in device pixels of `text` as [`sized_text`] draws it.
pub fn text_width(hdc: HDC, text: &[u16], dpi: u32, (size, weight): TextStyle) -> i32 {
    let mut extent = SIZE::default();
    with_font(hdc, -scaled(size, dpi), weight, || unsafe {
        let _ = GetTextExtentPoint32W(hdc, text, &mut extent);
    });
    extent.cx
}

/// Thickness in device pixels of the focus visual's two strokes, from the
/// control outward: a contrasting inner stroke, then the `text` outer one.
fn focus_widths(dpi: u32) -> (i32, i32) {
    (scaled(1, dpi).max(1), scaled(2, dpi).max(1))
}

/// How far the focus visual reaches beyond the control it surrounds.
pub fn focus_extent(dpi: u32) -> i32 {
    let (inner, outer) = focus_widths(dpi);
    inner + outer
}

/// Windows 11 focus visual: a 2 px `text` stroke around `rect`, separated
/// from the control by a 1 px contrasting stroke (white on light, near black
/// on dark), anti-aliased. `radius` is the corner radius of `rect` in device
/// pixels. Both strokes fall outside `rect`, so the window painting them
/// needs room around the control.
pub fn focus_ring(hdc: HDC, rect: windows::Win32::Foundation::RECT, radius: i32, dpi: u32) {
    let tokens = crate::theme::tokens();
    colored_focus_ring(hdc, rect, radius, dpi, (tokens.focus_inner, tokens.text));
}

/// [`focus_ring`] with these colors of the inner and the outer stroke.
pub fn colored_focus_ring(
    hdc: HDC,
    rect: windows::Win32::Foundation::RECT,
    radius: i32,
    dpi: u32,
    (inner_color, outer_color): (COLORREF, COLORREF),
) {
    let (inner, outer) = focus_widths(dpi);
    // (distance from `rect` to the stroke's outer edge, thickness, colour)
    for (reach, width, color) in [
        (inner, inner, inner_color),
        (inner + outer, outer, outer_color),
    ] {
        let frame = windows::Win32::Foundation::RECT {
            left: rect.left - reach,
            top: rect.top - reach,
            right: rect.right + reach,
            bottom: rect.bottom + reach,
        };
        stroke_frame(hdc, frame, (radius + reach) * 2, width, color);
    }
}

/// Focus visual for an owner-drawn child window. A child cannot paint
/// outside its own client rect, so the ring covers the control's outermost
/// pixels instead: its outer edge is `bounds` and `radius` the control's
/// corner radius there.
fn focus_ring_inside(hdc: HDC, bounds: windows::Win32::Foundation::RECT, radius: i32, dpi: u32) {
    let extent = focus_extent(dpi);
    let inset = windows::Win32::Foundation::RECT {
        left: bounds.left + extent,
        top: bounds.top + extent,
        right: bounds.right - extent,
        bottom: bounds.bottom - extent,
    };
    focus_ring(hdc, inset, (radius - extent).max(0), dpi);
}

/// Windows 11 push button (accent-filled when `look.primary`) on `background`.
pub fn fluent_button(
    hdc: HDC,
    rect: windows::Win32::Foundation::RECT,
    text: &mut [u16],
    dpi: u32,
    look: Look,
    background: HBRUSH,
) {
    let tokens = crate::theme::tokens();
    unsafe {
        let _ = FillRect(hdc, &rect, background);
    }
    let fill = if look.disabled {
        tokens.control_fill
    } else if look.primary && look.pressed {
        tokens.accent_pressed
    } else if look.primary && look.hot {
        tokens.accent_hover
    } else if look.primary {
        tokens.accent
    } else if look.pressed || look.hot {
        tokens.control_hover
    } else {
        tokens.control_fill
    };
    let border = if look.primary && !look.disabled {
        fill
    } else {
        tokens.stroke
    };
    rounded(
        hdc,
        crate::capture::Rect::new(rect.left + 1, rect.top + 1, rect.right - 1, rect.bottom - 1),
        corner_diameter(crate::theme::RADIUS_CONTROL, dpi),
        fill,
        border,
    );
    let color = if look.disabled {
        tokens.text_disabled
    } else if look.primary {
        tokens.accent_text
    } else {
        tokens.text
    };
    let mut inner = windows::Win32::Foundation::RECT {
        left: rect.left + scaled(8, dpi),
        right: rect.right - scaled(8, dpi),
        ..rect
    };
    ui_text(hdc, text, &mut inner, dpi, color, Align::Center);
    if look.focus {
        focus_ring_inside(hdc, rect, scaled(crate::theme::RADIUS_CONTROL, dpi), dpi);
    }
}

/// Horizontal padding on each side of a tab label, in 96-DPI pixels.
pub const TAB_PADDING: i32 = 12;

/// Windows 11 SelectorBar item: the label, with a short accent pill under
/// the selected item.
pub fn fluent_tab(
    hdc: HDC,
    rect: windows::Win32::Foundation::RECT,
    text: &mut [u16],
    dpi: u32,
    look: Look,
    background: HBRUSH,
) {
    let tokens = crate::theme::tokens();
    unsafe {
        let _ = FillRect(hdc, &rect, background);
    }
    let color = if look.selected || look.hot {
        tokens.text
    } else {
        tokens.text_secondary
    };
    let mut label = windows::Win32::Foundation::RECT {
        bottom: rect.bottom - scaled(4, dpi),
        ..rect
    };
    ui_text(hdc, text, &mut label, dpi, color, Align::Center);
    if look.selected {
        let half = scaled(8, dpi);
        let middle = (rect.left + rect.right) / 2;
        rounded(
            hdc,
            crate::capture::Rect::new(
                middle - half,
                rect.bottom - scaled(5, dpi),
                middle + half,
                rect.bottom - scaled(2, dpi),
            ),
            scaled(3, dpi),
            tokens.accent_ink,
            tokens.accent_ink,
        );
    }
    if look.focus {
        focus_ring_inside(hdc, rect, scaled(crate::theme::RADIUS_CONTROL, dpi), dpi);
    }
}

#[cfg(test)]
pub(crate) mod canvas;
#[cfg(test)]
mod tests;
