use serde_json::Value;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ffi", derive(uniffi::Record))]
#[derive(serde::Serialize)]
pub struct ThemeColors {
    pub name: String,
    pub is_dark: bool,
    pub foreground: String,
    pub background: String,
    pub cursor: String,
    pub selection: String,
    pub ansi: Vec<String>,
}

pub fn builtin_themes() -> Vec<ThemeColors> {
    include_str!("../data/themes.txt")
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (name, colors) = l.split_once('|').expect("name|colours");
            let c: Vec<_> = colors.split_whitespace().map(|c| format!("#{}", c.to_uppercase())).collect();
            theme(name.trim(), &c[0], &c[1], &c[2], &c[3], c[4..].to_vec())
        })
        .collect()
}

fn theme(name: &str, fg: &str, bg: &str, cursor: &str, selection: &str, ansi: Vec<String>) -> ThemeColors {
    ThemeColors {
        name: name.into(),
        is_dark: luminance(bg).unwrap_or(0.0) < 0.4,
        foreground: fg.into(),
        background: bg.into(),
        cursor: cursor.into(),
        selection: selection.into(),
        ansi,
    }
}

fn luminance(hex: &str) -> Option<f64> {
    let n = u32::from_str_radix(hex.strip_prefix('#')?, 16).ok()?;
    let ch = |shift: u32| {
        let c = ((n >> shift) & 255) as f64 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    Some(0.2126 * ch(16) + 0.7152 * ch(8) + 0.0722 * ch(0))
}

/// WCAG contrast ratio of two colours, 1 to 21.
pub fn contrast(a: &str, b: &str) -> f64 {
    let (a, b) = (luminance(a).unwrap_or(0.0), luminance(b).unwrap_or(0.0));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Reads a theme file from iTerm2 (`.itermcolors`), Windows Terminal (JSON), or Ghostty and kitty
/// (`key value` lines).
pub fn import_theme(name: &str, text: &str) -> Option<ThemeColors> {
    let t = text.trim_start_matches('\u{feff}').trim_start();
    let c: HashMap<String, String> = if t.starts_with("<?xml") || t.starts_with("<!DOCTYPE plist") || t.starts_with("<plist") {
        iterm(t)
    } else if t.starts_with('{') {
        windows_terminal(t)?
    } else {
        key_value(t)
    };
    let ansi: Vec<_> = (0..16).map(|i| c.get(&i.to_string()).cloned()).collect::<Option<_>>()?;
    let (fg, bg) = (c.get("fg")?, c.get("bg")?);
    let name = c.get("name").map_or(name, |n| n);
    Some(theme(name, fg, bg, c.get("cursor").unwrap_or(fg), c.get("selection").unwrap_or(&ansi[8]), ansi.clone()))
}

fn color(s: &str) -> Option<String> {
    let h = s.trim().trim_matches('"').trim_start_matches('#').trim_start_matches("0x");
    let h = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.get(..6)?.to_owned() };
    u32::from_str_radix(&h, 16).ok()?;
    Some(format!("#{}", h.to_uppercase()))
}

fn iterm(t: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    // <key>Ansi 3 Color</key><dict> … <key>Red Component</key><real>0.5</real> … </dict>
    for part in t.split("</dict>") {
        let Some((head, body)) = part.rsplit_once("<dict>") else { continue };
        let Some(name) = head.rsplit_once("<key>").and_then(|(_, k)| k.split_once("</key>")).map(|(k, _)| k) else { continue };
        let component = |c: &str| -> Option<u8> {
            let v = body.split_once(&format!("<key>{c} Component</key>"))?.1;
            let v = v.split_once('>')?.1.split_once('<')?.0.trim().parse::<f64>().ok()?;
            Some((v.clamp(0.0, 1.0) * 255.0).round() as u8)
        };
        let (Some(r), Some(g), Some(b)) = (component("Red"), component("Green"), component("Blue")) else { continue };
        let key = match name {
            "Foreground Color" => "fg",
            "Background Color" => "bg",
            "Cursor Color" => "cursor",
            "Selection Color" => "selection",
            n => match n.strip_prefix("Ansi ").and_then(|n| n.strip_suffix(" Color")) {
                Some(n) => n,
                None => continue,
            },
        };
        out.insert(key.to_owned(), format!("#{r:02X}{g:02X}{b:02X}"));
    }
    out
}

fn windows_terminal(t: &str) -> Option<HashMap<String, String>> {
    let v: Value = serde_json::from_str(t).ok()?;
    let mut out = HashMap::new();
    let names = [
        "black", "red", "green", "yellow", "blue", "purple", "cyan", "white", "brightBlack", "brightRed", "brightGreen",
        "brightYellow", "brightBlue", "brightPurple", "brightCyan", "brightWhite", "foreground", "background",
        "cursorColor", "selectionBackground",
    ];
    let keys = (0..16).map(|i| i.to_string()).chain(["fg", "bg", "cursor", "selection"].map(String::from));
    for (n, k) in names.iter().zip(keys) {
        out.extend(v[n].as_str().and_then(color).map(|c| (k, c)));
    }
    out.extend(v["name"].as_str().map(|n| ("name".into(), n.into())));
    Some(out)
}

fn key_value(t: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for l in t.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        let Some((k, v)) = l.split_once(['=', ' ', '\t']) else { continue };
        let v = v.trim_start_matches([' ', '\t', '=']);
        let (k, v) = match k.trim() {
            "palette" => match v.split_once('=') {
                Some((n, c)) => (n.trim().to_owned(), c),
                None => continue,
            },
            "foreground" => ("fg".into(), v),
            "background" => ("bg".into(), v),
            "cursor" | "cursor-color" => ("cursor".into(), v),
            "selection_background" | "selection-background" => ("selection".into(), v),
            k => match k.strip_prefix("color") {
                Some(n) => (n.to_owned(), v),
                None => continue,
            },
        };
        out.extend(color(v).map(|c| (k, c)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_themes_are_complete_and_readable() {
        let all = builtin_themes();
        assert!(all.len() >= 20);
        for t in &all {
            assert_eq!(t.ansi.len(), 16, "{}", t.name);
            for c in t.ansi.iter().chain([&t.foreground, &t.background, &t.cursor, &t.selection]) {
                assert!(c.len() == 7 && u32::from_str_radix(&c[1..], 16).is_ok(), "{} {c}", t.name);
            }
            assert!(contrast(&t.foreground, &t.background) >= 4.0, "{}: {:.1}", t.name, contrast(&t.foreground, &t.background));
        }
        let mut names: Vec<_> = all.iter().map(|t| &t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all.len());
        assert!(all.iter().any(|t| !t.is_dark));
    }

    #[test]
    fn imports() {
        let mut x = String::from("<?xml version=\"1.0\"?><plist><dict>");
        let mut kitty = String::from("# comment\nforeground #dddddd\nbackground #111111\n");
        let mut ghostty = String::from("background = 111111\nforeground = #dddddd\ncursor-color = #ffffff\n");
        for (i, name) in (0..16).map(|i| (i, format!("Ansi {i} Color"))).chain([(221, "Foreground Color".into()), (17, "Background Color".into())]) {
            let v = i as f64 / 255.0;
            x += &format!("<key>{name}</key>\n<dict><key>Blue Component</key><real>{v}</real><key>Green Component</key>\n<real>{v}</real><key>Red Component</key><real>{v}</real></dict>");
        }
        for i in 0..16 {
            kitty += &format!("color{i}   #{i:02x}{i:02x}{i:02x}\n");
            ghostty += &format!("palette = {i}=#{i:02x}{i:02x}{i:02x}\n");
        }
        x += "</dict></plist>";
        for t in [&x, &kitty, &ghostty] {
            let t = import_theme("mine", t).unwrap();
            assert_eq!((t.ansi[15].as_str(), t.foreground.as_str(), t.background.as_str(), t.is_dark), ("#0F0F0F", "#DDDDDD", "#111111", true));
        }
        assert!(import_theme("x", "nothing").is_none());
        assert!(import_theme("x", "{").is_none());
    }
}
