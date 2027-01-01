//! Draws a scene into an RGBA image on the CPU. Runs on the game-side IPC thread whenever the
//! scene or options change, never per frame; the render thread only uploads the finished image.

use ab_glyph_rasterizer::{Point, Rasterizer, point};
/// The bundled font type, for callers that keep it loaded.
pub use skrifa::FontRef;
use skrifa::charmap::Charmap;
use skrifa::instance::{LocationRef, Size};
use skrifa::metrics::GlyphMetrics;
use skrifa::outline::{DrawSettings, OutlineGlyphCollection, OutlinePen};
use skrifa::{GlyphId, MetadataProvider};

use crate::content::{Config, Person, Scene};

mod fallback;
use fallback::Fallbacks;

/// Noto Sans Medium, subset to Latin, Greek and Cyrillic (SIL OFL 1.1, see `assets/OFL.txt`).
/// Other scripts come from the system's fonts.
const FONT: &[u8] = include_bytes!("../assets/NotoSans-Medium-subset.ttf");

/// The bundled font. `None` only if the embedded file were broken (covered by a test).
pub fn font() -> Option<FontRef<'static>> {
    FontRef::new(FONT).ok()
}

/// The fonts at one text size: the bundled font first, then the system fonts that the text
/// needs (see [`fallback`]). `px` is the height from descender to ascender of the bundled font
/// (not the em size), which is how the overlay has always sized its text; fallback fonts are
/// drawn at the same em size, on the same baseline.
struct Face<'a> {
    fonts: Vec<Style<'a>>,
    ascent: f32,
    descent: f32,
}

/// One font of a [`Face`].
struct Style<'a> {
    charmap: Charmap<'a>,
    metrics: GlyphMetrics<'a>,
    outlines: OutlineGlyphCollection<'a>,
    /// Pixels per font unit.
    scale: f32,
}

impl<'a> Style<'a> {
    fn new(font: &FontRef<'a>, px_per_em: f32) -> Self {
        let units_per_em = font
            .metrics(Size::unscaled(), LocationRef::default())
            .units_per_em;
        Self {
            charmap: font.charmap(),
            metrics: font.glyph_metrics(Size::unscaled(), LocationRef::default()),
            outlines: font.outline_glyphs(),
            scale: px_per_em / f32::from(units_per_em.max(1)),
        }
    }
}

/// A glyph of one of a [`Face`]'s fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Glyph {
    font: usize,
    id: GlyphId,
}

impl<'a> Face<'a> {
    fn new(font: &FontRef<'a>, fallbacks: &[FontRef<'a>], px: f32) -> Self {
        let metrics = font.metrics(Size::unscaled(), LocationRef::default());
        let scale = px / (metrics.ascent - metrics.descent);
        let px_per_em = scale * f32::from(metrics.units_per_em);
        Self {
            fonts: std::iter::once(font)
                .chain(fallbacks)
                .map(|f| Style::new(f, px_per_em))
                .collect(),
            ascent: metrics.ascent * scale,
            descent: metrics.descent * scale,
        }
    }

    /// The first font with the character; missing characters draw as the bundled font's box.
    fn glyph(&self, c: char) -> Glyph {
        self.fonts
            .iter()
            .enumerate()
            .find_map(|(font, style)| {
                Some(Glyph {
                    font,
                    id: style.charmap.map(c)?,
                })
            })
            .unwrap_or(Glyph {
                font: 0,
                id: GlyphId::NOTDEF,
            })
    }

    fn advance(&self, glyph: Glyph) -> f32 {
        let style = &self.fonts[glyph.font];
        style.metrics.advance_width(glyph.id).unwrap_or(0.0) * style.scale
    }
}

/// The system fonts for the characters of `texts` that `font` lacks, in fallback order.
fn fallback_fonts<'f>(
    font: &FontRef<'_>,
    fallbacks: &'f Fallbacks,
    texts: &[&str],
) -> Vec<FontRef<'f>> {
    let charmap = font.charmap();
    let mut needed: Vec<(usize, FontRef<'f>)> = Vec::new();
    for c in texts.iter().flat_map(|t| t.chars()) {
        if charmap.map(c).is_some() || needed.iter().any(|(_, f)| f.charmap().map(c).is_some()) {
            continue;
        }
        if let Some(found) = fallbacks.find(c) {
            needed.push(found);
        }
    }
    needed.sort_by_key(|(i, _)| *i);
    needed.into_iter().map(|(_, f)| f).collect()
}

/// Premultiplied RGBA pixels, row by row, `width * height * 4` bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    /// Premultiplied pixel at (x, y).
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// Source-over blend of `rgb` with coverage `alpha` (0–1) at (x, y).
    fn blend(&mut self, x: i64, y: i64, rgb: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return;
        }
        let alpha = alpha.clamp(0.0, 1.0);
        if alpha <= 0.0 {
            return;
        }
        // Both are non-negative and within the image, checked above.
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        let i = ((y as usize) * (self.width as usize) + x as usize) * 4;
        let px = &mut self.pixels[i..i + 4];
        let keep = 1.0 - alpha;
        for c in 0..3 {
            px[c] = to_u8(f32::from(rgb[c]) * alpha + f32::from(px[c]) * keep);
        }
        px[3] = to_u8(255.0 * alpha + f32::from(px[3]) * keep);
    }
}

fn to_u8(v: f32) -> u8 {
    // Clamped to the u8 range first.
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    let v = v.round().clamp(0.0, 255.0) as u8;
    v
}

const BACKGROUND: [u8; 3] = [16, 18, 24];
const BACKGROUND_ALPHA: f32 = 0.78;
const TEXT: [u8; 3] = [242, 243, 247];
const DIM_TEXT: [u8; 3] = [170, 175, 186];
const TALKING: [u8; 3] = [67, 196, 129];
const SILENT: [u8; 3] = [112, 117, 130];
const MUTED: [u8; 3] = [237, 76, 79];

/// Layout in pixels at a scale of 1.
const PAD: f32 = 8.0;
const ROW: f32 = 26.0;
const NAME_PX: f32 = 15.0;
const HEADER_PX: f32 = 12.0;
const HEADER_ROW: f32 = 20.0;
const DOT_RADIUS: f32 = 5.0;
const GAP: f32 = 8.0;
const RADIUS: f32 = 8.0;
const MIN_WIDTH: f32 = 120.0;
const MAX_WIDTH: f32 = 320.0;

/// The overlay panel for `scene`, or `None` when there is nothing to show. `display_scale`
/// grows the panel on large screens (e.g. 2.0 at 4K); the per-game size and opacity come from
/// `config`.
pub fn render(
    config: &Config,
    scene: &Scene,
    font: &FontRef<'_>,
    display_scale: f32,
) -> Option<Image> {
    render_with(config, scene, font, Fallbacks::system(), display_scale)
}

fn render_with(
    config: &Config,
    scene: &Scene,
    font: &FontRef<'_>,
    fallbacks: &Fallbacks,
    display_scale: f32,
) -> Option<Image> {
    if !config.enabled || scene.people.is_empty() {
        return None;
    }
    let size = f32::from(config.size_percent.clamp(50, 200)) / 100.0;
    let u = (size * display_scale.clamp(0.5, 4.0)).max(0.25);
    let texts: Vec<&str> = std::iter::once(scene.channel.as_str())
        .chain(scene.people.iter().map(|p| p.name.as_str()))
        .collect();
    let extra = fallback_fonts(font, fallbacks, &texts);
    let name_font = Face::new(font, &extra, NAME_PX * u);
    let header_font = Face::new(font, &extra, HEADER_PX * u);
    let header = !scene.channel.is_empty();

    let text_left = PAD * u + DOT_RADIUS * 2.0 * u + GAP * u;
    let max_text = MAX_WIDTH * u - text_left - PAD * u;
    let names: Vec<String> = scene
        .people
        .iter()
        .map(|p| fit(&name_font, &p.name, max_text))
        .collect();
    let channel = fit(&header_font, &scene.channel, MAX_WIDTH * u - 2.0 * PAD * u);
    let widest_name = names
        .iter()
        .map(|n| width(&name_font, n))
        .fold(0.0, f32::max);
    let header_width = if header {
        width(&header_font, &channel) + 2.0 * PAD * u
    } else {
        0.0
    };
    let panel_w = (text_left + widest_name + PAD * u)
        .max(header_width)
        .clamp(MIN_WIDTH * u, MAX_WIDTH * u)
        .ceil();
    let header_h = if header { HEADER_ROW * u } else { 0.0 };
    // `people` is at most a few dozen entries.
    #[allow(clippy::cast_precision_loss)]
    let rows = scene.people.len() as f32;
    let panel_h = (PAD * u * 2.0 + header_h + ROW * u * rows).ceil();
    // Both are positive and bounded by MAX_WIDTH × 4 and a few thousand pixels.
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    let mut image = Image::new(panel_w as u32, panel_h as u32);

    rounded_rect(&mut image, RADIUS * u, BACKGROUND, BACKGROUND_ALPHA);
    let mut y = PAD * u;
    if header {
        let baseline = y + (HEADER_ROW * u + header_font.ascent + header_font.descent) / 2.0;
        draw_text(
            &mut image,
            &header_font,
            &channel,
            PAD * u,
            baseline,
            DIM_TEXT,
        );
        y += header_h;
    }
    for (person, name) in scene.people.iter().zip(&names) {
        let center_y = y + ROW * u / 2.0;
        let dot_x = PAD * u + DOT_RADIUS * u;
        circle(
            &mut image,
            dot_x,
            center_y,
            DOT_RADIUS * u,
            dot_color(person),
        );
        if person.talking {
            ring(
                &mut image,
                dot_x,
                center_y,
                DOT_RADIUS * u + 2.5 * u,
                1.2 * u,
                TALKING,
            );
        }
        let baseline = center_y + (name_font.ascent + name_font.descent) / 2.0;
        let color = if person.talking { TEXT } else { DIM_TEXT };
        draw_text(&mut image, &name_font, name, text_left, baseline, color);
        y += ROW * u;
    }

    let opacity = f32::from(config.opacity_percent.clamp(20, 100)) / 100.0;
    if opacity < 1.0 {
        for v in &mut image.pixels {
            *v = to_u8(f32::from(*v) * opacity);
        }
    }
    Some(image)
}

fn dot_color(person: &Person) -> [u8; 3] {
    if person.muted || person.deafened {
        MUTED
    } else if person.talking {
        TALKING
    } else {
        SILENT
    }
}

// The bundled font has no kerning data (no `kern` or `GPOS` table), so glyphs simply follow
// their advances; a test guards this. Fallback fonts are not kerned either: CJK text has
// none to speak of, and the overlay only shows short names.
fn width(font: &Face<'_>, text: &str) -> f32 {
    text.chars().map(|c| font.advance(font.glyph(c))).sum()
}

/// `text`, shortened with an ellipsis to fit `max` pixels.
fn fit(font: &Face<'_>, text: &str, max: f32) -> String {
    // Control and invisible formatting characters would draw as boxes; names are plain text.
    let clean: String = text.chars().filter(|&c| !invisible(c)).collect();
    if width(font, &clean) <= max {
        return clean;
    }
    let mut cut = clean;
    while !cut.is_empty() {
        cut.pop();
        let candidate = format!("{}…", cut.trim_end());
        if width(font, &candidate) <= max {
            return candidate;
        }
    }
    String::from("…")
}

/// Characters that have no look of their own: controls, zero-width joiners and spaces,
/// direction marks and variation selectors (e.g. the one that asks for a colour emoji).
fn invisible(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{FEFF}'
                | '\u{E0000}'..='\u{E01EF}'
        )
}

fn draw_text(image: &mut Image, font: &Face<'_>, text: &str, x: f32, baseline: f32, rgb: [u8; 3]) {
    let mut caret = x;
    for c in text.chars() {
        let glyph = font.glyph(c);
        draw_glyph(image, font, glyph, caret, baseline, rgb);
        caret += font.advance(glyph);
    }
}

/// Rasterizes one glyph with its origin at (`x`, `baseline`). The pixel box is snapped exactly
/// like `ab_glyph` did, so the text keeps its former look.
fn draw_glyph(
    image: &mut Image,
    font: &Face<'_>,
    glyph: Glyph,
    x: f32,
    baseline: f32,
    rgb: [u8; 3],
) {
    let style = &font.fonts[glyph.font];
    let Some(glyph) = style.outlines.get(glyph.id) else {
        return;
    };
    let mut pen = Curves::default();
    let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
    if glyph.draw(settings, &mut pen).is_err() {
        return;
    }
    // In font units, y up; truncated like the font's own integer outline box.
    let (x_min, y_min) = (pen.min.x.trunc(), pen.min.y.trunc());
    let (x_max, y_max) = (pen.max.x.trunc(), pen.max.y.trunc());
    // Blank glyphs such as the space have no box.
    if x_min >= x_max || y_min >= y_max {
        return;
    }
    let s = style.scale;
    let (x_trunc, x_fract) = (x.trunc(), x.fract());
    let (y_trunc, y_fract) = (baseline.trunc(), baseline.fract());
    let left = (x_min * s + x_fract).floor() + x_trunc;
    let top = (y_max * -s + y_fract).floor() + y_trunc;
    let right = (x_max * s + x_fract).ceil() + x_trunc;
    let bottom = (y_min * -s + y_fract).ceil() + y_trunc;
    let to_px = |p: Point| point(p.x * s + (x - left), p.y * -s + (baseline - top));
    // A glyph box is a few dozen pixels, positive by construction.
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    let mut rasterizer = Rasterizer::new((right - left) as usize, (bottom - top) as usize);
    for curve in &pen.curves {
        match *curve {
            Curve::Line(a, b) => rasterizer.draw_line(to_px(a), to_px(b)),
            Curve::Quad(a, b, c) => rasterizer.draw_quad(to_px(a), to_px(b), to_px(c)),
            Curve::Cubic(a, b, c, d) => {
                rasterizer.draw_cubic(to_px(a), to_px(b), to_px(c), to_px(d));
            }
        }
    }
    // Glyph boxes lie within the image size range.
    #[allow(clippy::cast_possible_truncation)]
    let (left, top) = (left as i64, top as i64);
    rasterizer.for_each_pixel_2d(|gx, gy, coverage| {
        image.blend(left + i64::from(gx), top + i64::from(gy), rgb, coverage);
    });
}

enum Curve {
    Line(Point, Point),
    Quad(Point, Point, Point),
    Cubic(Point, Point, Point, Point),
}

/// A glyph outline in font units, with the box around all its points (control points too).
struct Curves {
    curves: Vec<Curve>,
    start: Point,
    last: Point,
    min: Point,
    max: Point,
}

impl Default for Curves {
    fn default() -> Self {
        Self {
            curves: Vec::new(),
            start: point(0.0, 0.0),
            last: point(0.0, 0.0),
            min: point(f32::INFINITY, f32::INFINITY),
            max: point(f32::NEG_INFINITY, f32::NEG_INFINITY),
        }
    }
}

impl Curves {
    fn add(&mut self, x: f32, y: f32) -> Point {
        self.min = point(self.min.x.min(x), self.min.y.min(y));
        self.max = point(self.max.x.max(x), self.max.y.max(y));
        point(x, y)
    }
}

impl OutlinePen for Curves {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = self.add(x, y);
        self.last = self.start;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.add(x, y);
        self.curves.push(Curve::Line(self.last, p));
        self.last = p;
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let c = self.add(cx0, cy0);
        let p = self.add(x, y);
        self.curves.push(Curve::Quad(self.last, c, p));
        self.last = p;
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let c0 = self.add(cx0, cy0);
        let c1 = self.add(cx1, cy1);
        let p = self.add(x, y);
        self.curves.push(Curve::Cubic(self.last, c0, c1, p));
        self.last = p;
    }

    fn close(&mut self) {
        // The rasterizer needs closed contours.
        self.curves.push(Curve::Line(self.last, self.start));
        self.last = self.start;
    }
}

/// Coverage of a pixel centre at distance `d` from an edge (positive = inside), anti-aliased
/// over one pixel.
fn edge(d: f32) -> f32 {
    (d + 0.5).clamp(0.0, 1.0)
}

fn rounded_rect(image: &mut Image, radius: f32, rgb: [u8; 3], alpha: f32) {
    // Sizes are far below f32 precision limits.
    #[allow(clippy::cast_precision_loss)]
    let (w, h) = (image.width as f32, image.height as f32);
    for y in 0..image.height {
        for x in 0..image.width {
            #[allow(clippy::cast_precision_loss)]
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let cx = px.clamp(radius, w - radius);
            let cy = py.clamp(radius, h - radius);
            let d = radius - ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            image.blend(i64::from(x), i64::from(y), rgb, alpha * edge(d));
        }
    }
}

fn for_box(
    image: &mut Image,
    cx: f32,
    cy: f32,
    r: f32,
    mut f: impl FnMut(&mut Image, i64, i64, f32),
) {
    // Small, positive panel coordinates.
    #[allow(clippy::cast_possible_truncation)]
    let (x0, x1, y0, y1) = (
        (cx - r - 1.0).floor() as i64,
        (cx + r + 1.0).ceil() as i64,
        (cy - r - 1.0).floor() as i64,
        (cy + r + 1.0).ceil() as i64,
    );
    for y in y0..=y1 {
        for x in x0..=x1 {
            #[allow(clippy::cast_precision_loss)]
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            f(image, x, y, d);
        }
    }
}

fn circle(image: &mut Image, cx: f32, cy: f32, r: f32, rgb: [u8; 3]) {
    for_box(image, cx, cy, r, |img, x, y, d| {
        img.blend(x, y, rgb, edge(r - d))
    });
}

fn ring(image: &mut Image, cx: f32, cy: f32, r: f32, thickness: f32, rgb: [u8; 3]) {
    for_box(image, cx, cy, r, |img, x, y, d| {
        img.blend(x, y, rgb, edge(thickness / 2.0 - (d - r).abs()));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ingame_overlay::Corner;

    fn config() -> Config {
        Config {
            enabled: true,
            corner: Corner::TopLeft,
            size_percent: 100,
            opacity_percent: 100,
            show_whole_channel: false,
            show_channel_name: true,
        }
    }

    fn person(name: &str, talking: bool) -> Person {
        Person {
            name: name.into(),
            talking,
            muted: false,
            deafened: false,
            is_self: false,
        }
    }

    #[test]
    fn the_bundled_font_loads_and_covers_accents() {
        let font = font().expect("font");
        for c in ['A', 'ä', 'ß', 'Ж', 'λ', 'ő', '…'] {
            assert!(font.charmap().map(c).is_some(), "missing glyph for {c}");
        }
    }

    #[test]
    fn the_bundled_font_has_no_kerning_to_apply() {
        // The text layout uses plain advances; a font with kerning would need it applied.
        let font = font().expect("font");
        for tag in [*b"kern", *b"GPOS"] {
            assert!(font.table_data(skrifa::Tag::new(&tag)).is_none());
        }
    }

    #[test]
    fn nothing_to_draw_without_people_or_when_disabled() {
        let font = font().expect("font");
        let scene = Scene::default();
        assert!(render(&config(), &scene, &font, 1.0).is_none());
        let scene = Scene {
            channel: String::new(),
            people: vec![person("A", true)],
        };
        let off = Config {
            enabled: false,
            ..config()
        };
        assert!(render(&off, &scene, &font, 1.0).is_none());
    }

    #[test]
    fn rows_grow_the_panel_and_draw_the_talking_dot_and_text() {
        let font = font().expect("font");
        let one = Scene {
            channel: String::new(),
            people: vec![person("Ana", true)],
        };
        let two = Scene {
            channel: "Lobby".into(),
            people: vec![person("Ana", true), person("Bob", false)],
        };
        let a = render(&config(), &one, &font, 1.0).expect("image");
        let b = render(&config(), &two, &font, 1.0).expect("image");
        assert_eq!(a.height, 16 + 26);
        assert_eq!(b.height, 16 + 20 + 52);
        assert_eq!(a.width, 120);
        assert_eq!(a.pixels.len(), (a.width * a.height * 4) as usize);
        // The talking dot's centre is green and opaque.
        let dot = a.pixel(13, 21);
        assert_eq!(dot[3], 255);
        assert!(dot[1] > dot[0] && dot[1] > dot[2], "dot is {dot:?}");
        // Some pixels in the text area are bright (the glyphs).
        let bright = (26..60)
            .flat_map(|x| (8..34).map(move |y| (x, y)))
            .any(|(x, y)| a.pixel(x, y)[0] > 200);
        assert!(bright);
        // Corners are transparent (rounded).
        assert_eq!(a.pixel(0, 0)[3], 0);
        // Inside the background is the translucent panel colour.
        assert!(a.pixel(a.width - 4, a.height / 2)[3] > 150);
    }

    #[test]
    fn size_and_opacity_apply() {
        let font = font().expect("font");
        let scene = Scene {
            channel: String::new(),
            people: vec![person("Ana", true)],
        };
        let big = Config {
            size_percent: 200,
            ..config()
        };
        let image = render(&big, &scene, &font, 1.0).expect("image");
        assert_eq!(image.height, 2 * (16 + 26));
        let faint = Config {
            opacity_percent: 50,
            ..config()
        };
        let image = render(&faint, &scene, &font, 1.0).expect("image");
        let dot = image.pixel(13, 21);
        assert!((126..=129).contains(&dot[3]), "alpha {}", dot[3]);
        // Premultiplied: no colour channel exceeds alpha.
        assert!(
            image
                .pixels
                .chunks(4)
                .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3])
        );
    }

    #[test]
    fn long_names_are_shortened() {
        let font = font().expect("font");
        let scaled = Face::new(&font, &[], 15.0);
        let name = "A very long name that does not fit into the overlay at all";
        let short = fit(&scaled, name, 100.0);
        assert!(short.ends_with('…'));
        assert!(width(&scaled, &short) <= 100.0);
        assert_eq!(fit(&scaled, "Ana\u{7}", 100.0), "Ana");
        let scene = Scene {
            channel: String::new(),
            people: vec![person(name, true)],
        };
        let image = render(&config(), &scene, &font, 1.0).expect("image");
        assert!((300..=320).contains(&image.width), "width {}", image.width);
    }

    fn cjk_fallback() -> Fallbacks {
        Fallbacks::new(|| {
            vec![fallback::Candidate {
                path: std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/latin-and-cjk-subset.ttc"),
                index: 1,
                covers: fallback::cjk,
            }]
        })
    }

    #[test]
    fn names_in_the_bundled_font_never_look_for_system_fonts() {
        let font = font().expect("font");
        let scene = Scene {
            channel: "Lobby".into(),
            people: vec![person("Zoë", true), person("Дмитрий", false)],
        };
        let fallbacks = Fallbacks::new(|| panic!("looked for system fonts"));
        assert!(render_with(&config(), &scene, &font, &fallbacks, 1.0).is_some());
    }

    #[test]
    fn cjk_names_draw_with_a_system_font_instead_of_boxes() {
        let font = font().expect("font");
        let scene = Scene {
            channel: "中文".into(),
            people: vec![person("小明", true), person("Ana", true)],
        };
        let none = Fallbacks::new(Vec::new);
        let fallbacks = cjk_fallback();

        let bare = Face::new(&font, &fallback_fonts(&font, &none, &["小明"]), 15.0);
        assert_eq!(bare.glyph('小').id, GlyphId::NOTDEF);
        let extra = fallback_fonts(&font, &fallbacks, &["小明", "Ana"]);
        assert_eq!(extra.len(), 1);
        let face = Face::new(&font, &extra, 15.0);
        for c in ['小', '明'] {
            let glyph = face.glyph(c);
            assert_eq!(glyph.font, 1);
            assert_ne!(glyph.id, GlyphId::NOTDEF);
        }
        // Latin stays with the bundled font.
        assert_eq!(face.glyph('A').font, 0);
        // Same em size: an ideograph is about one em wide (15 px / 1.362 ≈ 11 px).
        let em = face.advance(face.glyph('小'));
        assert!((10.0..12.5).contains(&em), "advance {em}");

        let boxes = render_with(&config(), &scene, &font, &none, 1.0).expect("image");
        let glyphs = render_with(&config(), &scene, &font, &fallbacks, 1.0).expect("image");
        assert_eq!(boxes.height, glyphs.height);
        assert_ne!(boxes.pixels, glyphs.pixels);
    }

    #[test]
    fn invisible_characters_are_dropped() {
        let font = font().expect("font");
        let face = Face::new(&font, &[], 15.0);
        assert_eq!(fit(&face, "A\u{200D}n\u{FE0F}a\u{200B}", 100.0), "Ana");
    }
}
