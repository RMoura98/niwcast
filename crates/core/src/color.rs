//! Colours typed or copied as text, and the other ways to write them.
//!
//! Ported from Tinycast: Features/Clipboard/Model/{ColorValue,ColorSpaces,ColorFormat}.swift.

use serde::Serialize;

/// sRGB, each part 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Color {
    pub red: f64,
    pub green: f64,
    pub blue: f64,
    pub alpha: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ColorFormat {
    Hex,
    HexWithAlpha,
    Rgba,
    Hsl,
    HslWithAlpha,
    Oklch,
}

/// One row of the card's "Copy Color as…" menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ColorText {
    pub format: ColorFormat,
    pub title: &'static str,
    pub text: String,
}

/// Anything longer is not a colour, and this runs on every keystroke.
const LENGTH_LIMIT: usize = 64;

fn clamp(value: f64) -> f64 {
    if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 }
}

impl Color {
    pub fn new(red: f64, green: f64, blue: f64, alpha: f64) -> Self {
        Self { red: clamp(red), green: clamp(green), blue: clamp(blue), alpha: clamp(alpha) }
    }

    /// `#FF5733`, `#0f08`, `rgb()`, `hsl()` and `oklch()`, with commas or CSS4 spaces. Six bare hex
    /// digits count only with a letter among them, so `645075` stays a number.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim_matches(|c: char| c == ' ' || ('\t'..='\r').contains(&c));
        if text.is_empty() || text.len() > LENGTH_LIMIT {
            return None;
        }
        if text.ends_with(')') && text.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return functional(text);
        }
        match text.strip_prefix('#') {
            Some(digits) => hex(digits),
            None if text.len() == 6 && text.contains(|c: char| c.is_ascii_alphabetic()) => hex(text),
            None => None,
        }
    }

    /// Alpha that rounds to 255 is opaque, since every notation states 8 bits.
    pub fn has_alpha(&self) -> bool {
        (self.alpha * 255.0).round() < 255.0
    }

    pub fn from_hsl(hue: f64, saturation: f64, lightness: f64, alpha: f64) -> Self {
        let (saturation, lightness) = (clamp(saturation), clamp(lightness));
        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let sector = hue / 60.0;
        let second = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
        let base = lightness - chroma / 2.0;
        let (r, g, b) = match sector {
            s if s < 1.0 => (chroma, second, 0.0),
            s if s < 2.0 => (second, chroma, 0.0),
            s if s < 3.0 => (0.0, chroma, second),
            s if s < 4.0 => (0.0, second, chroma),
            s if s < 5.0 => (second, 0.0, chroma),
            _ => (chroma, 0.0, second),
        };
        Self::new(r + base, g + base, b + base, alpha)
    }

    /// Hue in degrees, then saturation and lightness from 0 to 1.
    pub fn hsl(&self) -> (f64, f64, f64) {
        let maximum = self.red.max(self.green).max(self.blue);
        let minimum = self.red.min(self.green).min(self.blue);
        let chroma = maximum - minimum;
        let lightness = (maximum + minimum) / 2.0;
        // Rounding can leave a tiny chroma at a lightness of 1, where the divisor is 0.
        let span = 1.0 - (2.0 * lightness - 1.0).abs();
        if chroma <= 0.0 || span <= 0.0 {
            return (0.0, 0.0, lightness);
        }
        let hue = 60.0
            * if maximum == self.red {
                ((self.green - self.blue) / chroma) % 6.0
            } else if maximum == self.green {
                (self.blue - self.red) / chroma + 2.0
            } else {
                (self.red - self.green) / chroma + 4.0
            };
        (if hue < 0.0 { hue + 360.0 } else { hue }, (chroma / span).min(1.0), lightness)
    }

    pub fn from_oklch(lightness: f64, chroma: f64, hue: f64, alpha: f64) -> Self {
        let (sin, cos) = hue.to_radians().sin_cos();
        let (a, b) = (chroma * cos, chroma * sin);
        let long = (lightness + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let medium = (lightness - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let short = (lightness - 0.0894841775 * a - 1.2914855480 * b).powi(3);
        let gamma = |c: f64| if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        Self::new(
            gamma(4.0767416621 * long - 3.3077115913 * medium + 0.2309699292 * short),
            gamma(-1.2684380046 * long + 2.6097574011 * medium - 0.3413193965 * short),
            gamma(-0.0041960863 * long - 0.7034186147 * medium + 1.7076147010 * short),
            alpha,
        )
    }

    /// Lightness 0 to 1, chroma, and hue in degrees.
    pub fn oklch(&self) -> (f64, f64, f64) {
        let linear = |c: f64| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let (r, g, b) = (linear(self.red), linear(self.green), linear(self.blue));
        let long = (0.4122215 * r + 0.5363325 * g + 0.0514460 * b).cbrt();
        let medium = (0.2119035 * r + 0.6806995 * g + 0.1073970 * b).cbrt();
        let short = (0.0883025 * r + 0.2817188 * g + 0.6299787 * b).cbrt();
        let lightness = 0.2104543 * long + 0.7936178 * medium - 0.0040720 * short;
        let a = 1.9779985 * long - 2.4285922 * medium + 0.4505937 * short;
        let b = 0.0259040 * long + 0.7827718 * medium - 0.8086758 * short;
        // Zero for a grey: the angle between two rounding errors would still name a hue.
        let hue = if a.abs() > 1e-6 || b.abs() > 1e-6 { b.atan2(a).to_degrees() } else { 0.0 };
        (lightness, a.hypot(b), if hue < 0.0 { hue + 360.0 } else { hue })
    }

    /// Every notation worth offering, the one Enter copies first.
    pub fn formats(&self) -> Vec<ColorText> {
        use ColorFormat::*;
        let order: &[ColorFormat] = if self.has_alpha() {
            &[HexWithAlpha, Hex, Rgba, Hsl, HslWithAlpha, Oklch]
        } else {
            &[Hex, Rgba, Hsl, Oklch]
        };
        order.iter().map(|f| ColorText { format: *f, title: f.title(), text: f.text(self) }).collect()
    }
}

impl ColorFormat {
    pub fn title(self) -> &'static str {
        match self {
            Self::Hex => "Hex",
            Self::HexWithAlpha => "Hex with Alpha",
            Self::Rgba => "RGBA",
            Self::Hsl => "HSL",
            Self::HslWithAlpha => "HSL with Alpha",
            Self::Oklch => "Oklch",
        }
    }

    pub fn text(self, color: &Color) -> String {
        let channel = |value: f64| (value * 255.0).round() as u8;
        let (r, g, b) = (channel(color.red), channel(color.green), channel(color.blue));
        // A rounded number prints without trailing zeros, so 1.000 reads 1.
        let decimal = |value: f64| ((value * 1000.0).round() / 1000.0).to_string();
        let tenth = |value: f64| ((value * 10.0).round() / 10.0).to_string();
        let percent = |value: f64| tenth(value * 100.0) + "%";
        match self {
            Self::Hex => format!("#{r:02X}{g:02X}{b:02X}"),
            Self::HexWithAlpha => format!("#{r:02X}{g:02X}{b:02X}{:02X}", channel(color.alpha)),
            Self::Rgba => format!("rgba({r}, {g}, {b}, {})", decimal(color.alpha)),
            Self::Hsl | Self::HslWithAlpha => {
                let (h, s, l) = color.hsl();
                let alpha =
                    if self == Self::HslWithAlpha { format!(", {}", decimal(color.alpha)) } else { String::new() };
                format!("hsl({}deg, {}, {}{alpha})", tenth(h), percent(s), percent(l))
            }
            Self::Oklch => {
                let (l, c, h) = color.oklch();
                let alpha = if color.has_alpha() { format!(" / {}", decimal(color.alpha)) } else { String::new() };
                format!("oklch({} {} {}deg{alpha})", percent(l), decimal(c), tenth(h))
            }
        }
    }
}

fn hex(digits: &str) -> Option<Color> {
    let values: Vec<f64> = digits.chars().map(|c| c.to_digit(16).map(f64::from)).collect::<Option<_>>()?;
    let channels: Vec<f64> = match values.len() {
        // Shorthand doubles each digit, so `#0f0` is `#00ff00`.
        3 | 4 => values.iter().map(|v| v * 17.0 / 255.0).collect(),
        6 | 8 => values.chunks(2).map(|v| (v[0] * 16.0 + v[1]) / 255.0).collect(),
        _ => return None,
    };
    Some(Color::new(channels[0], channels[1], channels[2], channels.get(3).copied().unwrap_or(1.0)))
}

fn functional(text: &str) -> Option<Color> {
    let (function, body) = text.strip_suffix(')')?.split_once('(')?;
    let parts = arguments(body)?;
    let alpha = match parts.len() {
        3 => 1.0,
        4 => component(parts[3], 1.0)?,
        _ => return None,
    };
    match function.to_ascii_lowercase().as_str() {
        "rgb" | "rgba" => Some(Color::new(
            component(parts[0], 255.0)?,
            component(parts[1], 255.0)?,
            component(parts[2], 255.0)?,
            alpha,
        )),
        // CSS writes both as percentages; a bare `100` would read as 1 and answer white.
        "hsl" | "hsla" => Some(Color::from_hsl(angle(parts[0])?, percentage(parts[1])?, percentage(parts[2])?, alpha)),
        "oklch" => {
            // A percentage chroma is a share of 0.4, the bound CSS gives it.
            let scale = if parts[1].ends_with('%') { 0.4 } else { 1.0 };
            let chroma = component(parts[1], 1.0)? * scale;
            Some(Color::from_oklch(component(parts[0], 1.0)?, chroma, angle(parts[2])?, alpha))
        }
        _ => None,
    }
}

/// Commas, or spaces with the alpha behind a slash; never mixed.
fn arguments(body: &str) -> Option<Vec<&str>> {
    let parts: Vec<&str> = if body.contains(',') {
        if body.contains('/') {
            return None;
        }
        body.split(',').map(str::trim).collect()
    } else {
        let sides: Vec<Vec<&str>> = body.split('/').map(|side| side.split_whitespace().collect()).collect();
        match &sides[..] {
            [channels] if channels.len() == 3 => channels.clone(),
            [channels, alpha] if channels.len() == 3 && alpha.len() == 1 => [&channels[..], alpha].concat(),
            _ => return None,
        }
    };
    parts.iter().all(|p| !p.is_empty()).then_some(parts)
}

/// A share of `scale`; a trailing `%` is always a share of the whole.
fn component(text: &str, scale: f64) -> Option<f64> {
    if !text.chars().all(|c| c.is_ascii_digit() || ".-%".contains(c)) {
        return None;
    }
    let value = match text.strip_suffix('%') {
        Some(percent) => percent.parse::<f64>().ok()? / 100.0,
        None => text.parse::<f64>().ok()? / scale,
    };
    value.is_finite().then_some(value)
}

fn percentage(text: &str) -> Option<f64> {
    text.ends_with('%').then(|| component(text, 1.0))?
}

/// Degrees from 0 to 360, so `-30deg` and `330` agree.
fn angle(text: &str) -> Option<f64> {
    let lower = text.to_ascii_lowercase();
    let degrees: f64 = lower.strip_suffix("deg").unwrap_or(&lower).parse().ok()?;
    degrees.is_finite().then(|| degrees.rem_euclid(360.0))
}

#[cfg(test)]
mod tests {
    //! From Tinycast's ClipboardTests+Colors.swift.
    use super::*;

    fn close(a: Color, b: Color) -> bool {
        [(a.red, b.red), (a.green, b.green), (a.blue, b.blue), (a.alpha, b.alpha)]
            .iter()
            .all(|(x, y)| (x - y).abs() < 1.0 / 255.0)
    }

    #[test]
    fn known_notations_are_read() {
        let c = |r: f64, g: f64, b: f64, a: f64| Color::new(r / 255.0, g / 255.0, b / 255.0, a);
        for (text, expected) in [
            ("#FF5733", c(255.0, 87.0, 51.0, 1.0)),
            ("#645075", c(100.0, 80.0, 117.0, 1.0)),
            ("#0f0", c(0.0, 255.0, 0.0, 1.0)),
            ("#0f08", c(0.0, 255.0, 0.0, 136.0 / 255.0)),
            ("rgb(255, 87, 51)", c(255.0, 87.0, 51.0, 1.0)),
            ("rgb(0 255 0 / 0.5)", c(0.0, 255.0, 0.0, 0.5)),
            ("rgba(255,87,51,0.5)", c(255.0, 87.0, 51.0, 0.5)),
            ("hsl(120, 100%, 50%)", c(0.0, 255.0, 0.0, 1.0)),
            ("hsl(10.6deg 100% 60%)", c(255.0, 87.0, 51.0, 1.0)),
            ("oklch(62.7955% 0.257683 29.2338)", c(255.0, 0.0, 0.0, 1.0)),
            ("oklch(0.627955 64.42% 29.2338deg / 0.5)", c(255.0, 0.0, 0.0, 0.5)),
        ] {
            assert!(close(Color::parse(text).expect(text), expected), "{text}");
        }
        for (text, hex) in [("FF5733", "#FF5733"), ("abcdef", "#ABCDEF"), ("12345a", "#12345A"), (" \t0aBcD0\n", "#0ABCD0")] {
            assert_eq!(Color::parse(text), Color::parse(hex), "{text}");
        }
        for text in [
            "rgba(255, 87, 51)", "rgb(255, 87, 51, 0.5)", "hsla(120, 100%, 50%)", "hsl(120, 100%, 50%, 0.5)",
            "hsl(120, 100%, 50%, 50%)", "rgb(0 255 0)", "rgb(255,\n87,\n51)", "rgb(0\n255\n0)",
        ] {
            assert!(Color::parse(text).is_some(), "{text}");
        }
    }

    #[test]
    fn anything_else_is_not_a_colour() {
        let long = format!("#{}", "f".repeat(96));
        for text in [
            "645075", "127606", "859367", "123456", "000000", " \t012345\n",
            "#FF5733 and more", "rgb(255, 87, 51) plus", "(255, 87, 51)", "#", "rgb", "abc", "abcd", "abcde",
            "abcdef0", "FF573380", "FF5G33", "FF 733", "FF5733 and more", "#GGGGGG", "#12345", "report.pdf",
            "rgb(1, 2)", "rgb(1, 2, 3", "hsl(1, 2, 3, 4, 5)", "cmyk(0, 1, 1, 0)", "255, 87, 51", &long,
            "rgb(nan, 0, 0)", "hsl(inf, 100%, 50%)", "rgb(1e400, 0, 0)", "rgba(0, 0, 0, nan)",
            "hsl(120, 100, 50)", "hsl(120 100 50)", "hsla(120, 100, 50, 1)", "rgb(255,,87,51)", "rgb(255,87,51,)",
            "rgb(255, 87)", "rgb()", "rgb(1,2,3,4,5)", "rgb(1/2, 3, 4)", "rgb(255, 87, 51 / 0.5)",
            "rgb(0 255 0 / 0.5 / 1)", "rgb(/0.5)", "rgb(0 255 / 0.5)", "hsl(120 100% / 50%)", "rgb(0 / 255 0)",
            "rgb(0 255 0 0)", "rgb(0x10, 0, 0)", "rgb(1e2, 0, 0)", "rgb(+255, 0, 0)", "#\u{ff46}\u{ff46}\u{ff46}",
        ] {
            assert_eq!(Color::parse(text), None, "{text}");
        }
    }

    #[test]
    fn each_format_is_written_as_tinycast_writes_it() {
        use ColorFormat::*;
        for (input, format, expected) in [
            ("#FF5733", Hex, "#FF5733"),
            ("#FF5733", Rgba, "rgba(255, 87, 51, 1)"),
            ("#FF5733", Hsl, "hsl(10.6deg, 100%, 60%)"),
            ("#FF5733", Oklch, "oklch(68% 0.21 33.7deg)"),
            ("rgba(255, 87, 51, 0.5)", HexWithAlpha, "#FF573380"),
            ("#DDDDDD", Oklch, "oklch(89.8% 0 0deg)"),
            ("rgba(0, 255, 0, 0.5)", Oklch, "oklch(86.6% 0.295 142.5deg / 0.5)"),
            ("#0f0f", HexWithAlpha, "#00FF00FF"),
        ] {
            assert_eq!(format.text(&Color::parse(input).unwrap()), expected);
        }
        let offered = |text: &str| Color::parse(text).unwrap().formats().iter().map(|f| f.format).collect::<Vec<_>>();
        assert_eq!(offered("#FF5733"), [Hex, Rgba, Hsl, Oklch]);
        assert_eq!(offered("#000000FF"), [Hex, Rgba, Hsl, Oklch]);
        assert_eq!(offered("rgba(255, 87, 51, 0.5)"), [HexWithAlpha, Hex, Rgba, Hsl, HslWithAlpha, Oklch]);
        assert!(Color::parse("rgb(100%, 100%, 99.99999999999999%)").unwrap().hsl().1.is_finite());
    }

    #[test]
    fn copied_colours_read_back_the_same() {
        let mut count = 0;
        for r in (0..=255).step_by(17) {
            for g in (0..=255).step_by(29) {
                for b in (0..=255).step_by(43) {
                    for a in [255, 128] {
                        let part = |v: i32| f64::from(v) / 255.0;
                        let color = Color::new(part(r), part(g), part(b), part(a));
                        for row in color.formats().iter().filter(|f| f.format != ColorFormat::Oklch) {
                            let mut parsed = Color::parse(&row.text).expect(&row.text);
                            if parsed.has_alpha() != color.has_alpha() {
                                parsed.alpha = color.alpha;
                            }
                            assert!(close(parsed, color), "{}", row.text);
                            count += 1;
                        }
                    }
                }
            }
        }
        assert!(count > 500);
    }
}
