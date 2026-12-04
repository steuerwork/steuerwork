//! Checks the colour tokens in `static/css/tokens.css`.
//!
//! Every pair of colours that components combine must meet the WCAG 2.2
//! contrast minimum in both themes: 4.5:1 for text and 3:1 for focus rings,
//! control boundaries and other meaningful graphics. The two dark rules
//! (system preference and explicit choice) must stay identical.

#![allow(
    clippy::float_arithmetic,
    reason = "colour contrast maths; no money is involved"
)]

use std::collections::BTreeMap;

const TOKENS: &str = include_str!("../static/css/tokens.css");

const TEXT: f64 = 4.5;
const NON_TEXT: f64 = 3.0;

/// (foreground, background, minimum ratio), token names without `--sw-`.
const PAIRS: &[(&str, &str, f64)] = &[
    ("text", "canvas", TEXT),
    ("text", "surface", TEXT),
    ("text", "surface-raised", TEXT),
    ("text", "surface-muted", TEXT),
    ("text-muted", "canvas", TEXT),
    ("text-muted", "surface", TEXT),
    ("text-muted", "surface-raised", TEXT),
    ("text-muted", "surface-muted", TEXT),
    ("link", "canvas", TEXT),
    ("link", "surface", TEXT),
    ("link", "surface-muted", TEXT),
    ("on-primary", "primary", TEXT),
    ("on-primary", "primary-hover", TEXT),
    ("on-primary-soft", "primary-soft", TEXT),
    // Selected cells of the entry table are tinted primary-soft, outlined
    // in primary; their values, links and marks must stay readable.
    ("text", "primary-soft", TEXT),
    ("text-muted", "primary-soft", TEXT),
    ("link", "primary-soft", TEXT),
    ("danger", "primary-soft", NON_TEXT),
    ("primary", "primary-soft", NON_TEXT),
    ("on-danger-action", "danger-action", TEXT),
    ("on-danger-action", "danger-action-hover", TEXT),
    ("success", "success-bg", TEXT),
    ("warning", "warning-bg", TEXT),
    ("danger", "danger-bg", TEXT),
    ("info", "info-bg", TEXT),
    ("text", "info-bg", TEXT),
    ("text", "success-bg", TEXT),
    ("text", "warning-bg", TEXT),
    ("text", "danger-bg", TEXT),
    ("success", "surface", TEXT),
    ("warning", "surface", TEXT),
    ("danger", "surface", TEXT),
    ("info", "surface", TEXT),
    ("on-accent", "accent-violet", TEXT),
    ("on-accent", "accent-aqua", TEXT),
    ("on-accent", "accent-lime", TEXT),
    ("on-accent", "accent-peach", TEXT),
    ("on-accent", "accent-sun", TEXT),
    ("focus", "canvas", NON_TEXT),
    ("focus", "surface", NON_TEXT),
    ("focus", "surface-raised", NON_TEXT),
    ("focus", "surface-muted", NON_TEXT),
    ("focus", "primary-soft", NON_TEXT),
    ("focus", "info-bg", NON_TEXT),
    ("focus", "success-bg", NON_TEXT),
    ("focus", "warning-bg", NON_TEXT),
    ("focus", "danger-bg", NON_TEXT),
    ("control-border", "canvas", NON_TEXT),
    ("control-border", "surface", NON_TEXT),
    ("control-border", "surface-raised", NON_TEXT),
    ("control-border", "surface-muted", NON_TEXT),
    ("primary", "canvas", NON_TEXT),
    ("primary", "surface", NON_TEXT),
    ("primary", "surface-raised", NON_TEXT),
    ("primary", "surface-muted", NON_TEXT),
    ("danger-action", "canvas", NON_TEXT),
    ("danger-action", "surface", NON_TEXT),
    ("danger-action", "surface-raised", NON_TEXT),
    ("danger-action", "surface-muted", NON_TEXT),
    ("chart-1", "surface", NON_TEXT),
    ("chart-2", "surface", NON_TEXT),
    ("chart-3", "surface", NON_TEXT),
    ("chart-4", "surface", NON_TEXT),
    ("chart-5", "surface", NON_TEXT),
    ("chart-1", "canvas", NON_TEXT),
    ("chart-2", "canvas", NON_TEXT),
    ("chart-3", "canvas", NON_TEXT),
    ("chart-4", "canvas", NON_TEXT),
    ("chart-5", "canvas", NON_TEXT),
];

/// The stylesheet with all `/* … */` comments removed.
fn css() -> String {
    let mut out = String::with_capacity(TOKENS.len());
    let mut rest = TOKENS;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        let end = rest[start..].find("*/").expect("unterminated comment");
        rest = &rest[start + end + 2..];
    }
    out.push_str(rest);
    out
}

/// Returns the declarations of the first rule whose selector is `selector`.
fn rule(selector: &str) -> BTreeMap<String, String> {
    let css = css();
    let start = css
        .find(&format!("{selector} {{"))
        .unwrap_or_else(|| panic!("rule `{selector}` not found"));
    let body_start = start + css[start..].find('{').unwrap() + 1;
    let body_len = css[body_start..].find('}').unwrap();
    css[body_start..body_start + body_len]
        .split(';')
        .filter_map(|decl| {
            let (name, value) = decl.split_once(':')?;
            let name = name.trim().strip_prefix("--sw-")?;
            Some((name.to_owned(), value.trim().to_owned()))
        })
        .collect()
}

fn light() -> BTreeMap<String, String> {
    rule(":root")
}

fn dark() -> BTreeMap<String, String> {
    let mut tokens = light();
    tokens.extend(rule(":root[data-theme=\"dark\"]"));
    tokens
}

fn rgb(hex: &str) -> [u8; 3] {
    let hex = hex
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .unwrap_or_else(|| panic!("`{hex}` is not a #RRGGBB colour"));
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).unwrap();
    [channel(0), channel(2), channel(4)]
}

/// WCAG 2.2 relative luminance.
fn luminance(hex: &str) -> f64 {
    let [r, g, b] = rgb(hex).map(|c| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: &str, b: &str) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn failures(theme: &BTreeMap<String, String>) -> Vec<String> {
    PAIRS
        .iter()
        .filter_map(|&(fg, bg, min)| {
            let ratio = contrast(&theme[fg], &theme[bg]);
            (ratio < min).then(|| format!("{fg} on {bg}: {ratio:.2} < {min}"))
        })
        .collect()
}

#[test]
fn light_theme_meets_contrast_minimums() {
    assert_eq!(failures(&light()), Vec::<String>::new());
}

#[test]
fn dark_theme_meets_contrast_minimums() {
    assert_eq!(failures(&dark()), Vec::<String>::new());
}

#[test]
fn both_dark_rules_are_identical() {
    assert_eq!(
        rule(":root:not([data-theme=\"light\"])"),
        rule(":root[data-theme=\"dark\"]")
    );
}

#[test]
fn dark_rules_only_override_known_tokens() {
    let light = light();
    let unknown: Vec<_> = rule(":root[data-theme=\"dark\"]")
        .into_keys()
        .filter(|name| !light.contains_key(name))
        .collect();
    assert_eq!(unknown, Vec::<String>::new());
}

#[test]
fn contrast_matches_known_values() {
    // Black on white is the maximum, 21:1; equal colours give 1:1.
    assert!((contrast("#000000", "#FFFFFF") - 21.0).abs() < 1e-9);
    assert!((contrast("#5736D5", "#5736D5") - 1.0).abs() < 1e-9);
}
