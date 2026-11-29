//! Material Design 3 colour scheme from one seed colour (`specs/material-ui`, task 1).
//!
//! Colours are built in OKLab/OKLCH: the seed gives the hue and the chroma, and the tone is
//! the perceptual lightness (0 black .. 100 white). Chroma is lowered when a colour would
//! leave the sRGB gamut, so every colour can be shown.

use eframe::egui::Color32;

/// Chroma of the neutral surfaces and outlines, relative to the seed.
const NEUTRAL_CHROMA: f32 = 0.08;
/// Chroma of the neutral variant (text variant, outlines).
const NEUTRAL_VARIANT_CHROMA: f32 = 0.16;
/// Chroma of the secondary family, relative to the seed.
const SECONDARY_CHROMA: f32 = 0.33;
/// Fixed seed of the error role.
const ERROR_SEED: Color32 = Color32::from_rgb(179, 38, 30);

/// Ready seed colours offered in the settings: (name, colour).
pub const SEEDS: [(&str, Color32); 6] = [
    ("Синий", Color32::from_rgb(0x41, 0x69, 0xE1)),
    ("Бирюзовый", Color32::from_rgb(0x00, 0x89, 0x7B)),
    ("Фиолетовый", Color32::from_rgb(0x67, 0x50, 0xA4)),
    ("Зелёный", Color32::from_rgb(0x38, 0x8E, 0x3C)),
    ("Оранжевый", Color32::from_rgb(0xE6, 0x51, 0x00)),
    ("Графит", Color32::from_rgb(0x54, 0x6E, 0x7A)),
];

/// Colour roles of one mode (light or dark), as in Material Design 3.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scheme {
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub secondary: Color32,
    pub on_secondary: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,
    pub surface: Color32,
    pub surface_dim: Color32,
    pub surface_container_lowest: Color32,
    pub surface_container_low: Color32,
    pub surface_container: Color32,
    pub surface_container_high: Color32,
    pub surface_container_highest: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline: Color32,
    pub outline_variant: Color32,
    pub error: Color32,
    pub on_error: Color32,
    pub error_container: Color32,
    pub on_error_container: Color32,
}

/// Colour of the seed's hue and chroma at lightness `tone` (0..100).
pub fn tone(seed: Color32, tone: f32) -> Color32 {
    at_tone(seed, tone, 1.0)
}

/// Near-neutral colour with the seed's hue.
pub fn neutral(seed: Color32, tone: f32) -> Color32 {
    at_tone(seed, tone, NEUTRAL_CHROMA)
}

/// Neutral colour with a little more chroma, for variant text and outlines.
pub fn neutral_variant(seed: Color32, tone: f32) -> Color32 {
    at_tone(seed, tone, NEUTRAL_VARIANT_CHROMA)
}

/// Colour roles of the seed for the light (`dark == false`) or the dark mode.
pub fn scheme(seed: Color32, dark: bool) -> Scheme {
    let p = |t: f32| tone(seed, t);
    let s = |t: f32| at_tone(seed, t, SECONDARY_CHROMA);
    let n = |t: f32| neutral(seed, t);
    let nv = |t: f32| neutral_variant(seed, t);
    let e = |t: f32| tone(ERROR_SEED, t);
    if dark {
        Scheme {
            primary: p(80.0),
            on_primary: p(20.0),
            primary_container: p(30.0),
            on_primary_container: p(90.0),
            secondary: s(80.0),
            on_secondary: s(20.0),
            secondary_container: s(30.0),
            on_secondary_container: s(90.0),
            surface: n(6.0),
            surface_dim: n(6.0),
            surface_container_lowest: n(4.0),
            surface_container_low: n(10.0),
            surface_container: n(12.0),
            surface_container_high: n(17.0),
            surface_container_highest: n(22.0),
            on_surface: n(90.0),
            on_surface_variant: nv(80.0),
            outline: nv(60.0),
            outline_variant: nv(30.0),
            error: e(80.0),
            on_error: e(20.0),
            error_container: e(30.0),
            on_error_container: e(90.0),
        }
    } else {
        Scheme {
            primary: p(40.0),
            on_primary: p(100.0),
            primary_container: p(90.0),
            on_primary_container: p(10.0),
            secondary: s(40.0),
            on_secondary: s(100.0),
            secondary_container: s(90.0),
            on_secondary_container: s(10.0),
            surface: n(98.0),
            surface_dim: n(87.0),
            surface_container_lowest: n(100.0),
            surface_container_low: n(96.0),
            surface_container: n(94.0),
            surface_container_high: n(92.0),
            surface_container_highest: n(90.0),
            on_surface: n(10.0),
            on_surface_variant: nv(30.0),
            outline: nv(50.0),
            outline_variant: nv(80.0),
            error: e(40.0),
            on_error: e(100.0),
            error_container: e(90.0),
            on_error_container: e(10.0),
        }
    }
}

/// WCAG contrast ratio of two colours, from 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

fn luminance(c: Color32) -> f32 {
    0.2126 * srgb_to_linear(c.r()) + 0.7152 * srgb_to_linear(c.g()) + 0.0722 * srgb_to_linear(c.b())
}

/// OKLab colour: lightness and the two opponent axes.
#[derive(Clone, Copy)]
struct Lab {
    l: f32,
    a: f32,
    b: f32,
}

fn srgb_to_linear(channel: u8) -> f32 {
    let c = f32::from(channel) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

fn to_lab(c: Color32) -> Lab {
    let r = srgb_to_linear(c.r());
    let g = srgb_to_linear(c.g());
    let b = srgb_to_linear(c.b());
    // Matrices of Björn Ottosson's OKLab (public domain), at f32 precision.
    let l = (0.412_221_5 * r + 0.536_332_5 * g + 0.051_446 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_397 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_8 * g + 0.629_978_7 * b).cbrt();
    Lab {
        l: 0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        a: 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        b: 0.025_904_037 * l + 0.782_771_8 * m - 0.808_675_8 * s,
    }
}

/// Linear sRGB channels of a Lab colour; they may lie outside 0..1.
fn lab_to_linear(lab: Lab) -> [f32; 3] {
    let l_ = lab.l + 0.396_337_78 * lab.a + 0.215_803_76 * lab.b;
    let m_ = lab.l - 0.105_561_35 * lab.a - 0.063_854_17 * lab.b;
    let s_ = lab.l - 0.089_484_18 * lab.a - 1.291_485_5 * lab.b;
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_93 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

fn in_gamut(linear: [f32; 3]) -> bool {
    linear.iter().all(|&c| (0.0..=1.0).contains(&c))
}

fn from_lab(lab: Lab) -> Color32 {
    let [r, g, b] = lab_to_linear(lab);
    Color32::from_rgb(linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b))
}

/// Seed hue with `chroma_factor` times the seed chroma at lightness `tone`.
/// Chroma is lowered by bisection until the colour fits into sRGB.
fn at_tone(seed: Color32, tone: f32, chroma_factor: f32) -> Color32 {
    let base = to_lab(seed);
    let chroma = base.a.hypot(base.b) * chroma_factor;
    let hue = base.b.atan2(base.a);
    let l = (tone / 100.0).clamp(0.0, 1.0);
    let make = |c: f32| Lab {
        l,
        a: c * hue.cos(),
        b: c * hue.sin(),
    };
    if in_gamut(lab_to_linear(make(chroma))) {
        return from_lab(make(chroma));
    }
    let (mut lo, mut hi) = (0.0_f32, chroma);
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if in_gamut(lab_to_linear(make(mid))) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    from_lab(make(lo))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Color32, b: Color32) -> bool {
        a.r().abs_diff(b.r()) <= 1 && a.g().abs_diff(b.g()) <= 1 && a.b().abs_diff(b.b()) <= 1
    }

    #[test]
    fn contrast_of_scheme_roles() {
        for (name, seed) in SEEDS {
            for dark in [false, true] {
                let s = scheme(seed, dark);
                let ctx = format!("{name}, dark={dark}");
                assert!(contrast(s.on_surface, s.surface) >= 4.5, "on_surface {ctx}");
                assert!(contrast(s.on_primary, s.primary) >= 4.5, "on_primary {ctx}");
                assert!(
                    contrast(s.on_surface, s.surface_container_high) >= 4.5,
                    "container {ctx}"
                );
            }
        }
    }

    #[test]
    fn tone_extremes_are_black_and_white() {
        for (_, seed) in SEEDS {
            let black = tone(seed, 0.0);
            let white = tone(seed, 100.0);
            assert!(
                black.r() <= 5 && black.g() <= 5 && black.b() <= 5,
                "{black:?}"
            );
            assert!(
                white.r() >= 250 && white.g() >= 250 && white.b() >= 250,
                "{white:?}"
            );
        }
    }

    #[test]
    fn oklab_round_trip() {
        let colours = [
            Color32::from_rgb(0x41, 0x69, 0xE1),
            Color32::from_rgb(12, 200, 99),
            Color32::from_rgb(255, 0, 0),
            Color32::from_rgb(3, 3, 3),
            Color32::from_rgb(180, 128, 64),
        ];
        for c in colours {
            assert!(close(from_lab(to_lab(c)), c), "{c:?}");
        }
    }

    #[test]
    fn neutral_has_less_chroma() {
        let seed = Color32::from_rgb(0x41, 0x69, 0xE1);
        assert!(
            to_lab(neutral(seed, 50.0))
                .a
                .hypot(to_lab(neutral(seed, 50.0)).b)
                < to_lab(tone(seed, 50.0)).a.hypot(to_lab(tone(seed, 50.0)).b)
        );
    }
}
