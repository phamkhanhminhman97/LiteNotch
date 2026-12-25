//! Pure helpers: what kind of thing was copied, search query parsing, display strings.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind {
    Text = 0,
    Link = 1,
    Color = 2,
    Image = 3,
    Files = 4,
}

impl Kind {
    pub fn from_i64(v: i64) -> Kind {
        match v {
            1 => Kind::Link,
            2 => Kind::Color,
            3 => Kind::Image,
            4 => Kind::Files,
            _ => Kind::Text,
        }
    }
}

/// Kind of a copied string. Images and files are decided by the pasteboard types instead.
pub fn classify_text(s: &str) -> Kind {
    if parse_color(s).is_some() {
        Kind::Color
    } else if is_link(s) {
        Kind::Link
    } else {
        Kind::Text
    }
}

pub fn is_link(s: &str) -> bool {
    let s = s.trim();
    if s.len() < 4 || s.len() > 2048 || s.chars().any(char::is_whitespace) {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("www.") {
        return rest.contains('.') && !rest.ends_with('.');
    }
    match lower.split_once("://") {
        Some((scheme, rest)) => {
            matches!(scheme, "http" | "https" | "ftp" | "file" | "ssh") && !rest.is_empty()
        }
        None => lower.starts_with("mailto:") && lower.contains('@'),
    }
}

/// Host of a link for display, without the www prefix.
pub fn link_host(s: &str) -> &str {
    let s = s.trim();
    let rest = s.split_once("://").map_or(s, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

/// Parses CSS colours: #RGB, #RGBA, #RRGGBB, #RRGGBBAA, rgb(), rgba(), hsl(), hsla().
pub fn parse_color(s: &str) -> Option<(f64, f64, f64, f64)> {
    let s = s.trim();
    if s.len() > 48 {
        return None;
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    let lower = s.to_ascii_lowercase();
    let (name, args) = lower.strip_suffix(')')?.split_once('(')?;
    let parts: Vec<&str> = args
        .split([',', '/', ' '])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let alpha = match parts.get(3) {
        Some(a) => unit(a, 1.0)?,
        None => 1.0,
    };
    match name.trim() {
        "rgb" | "rgba" => Some((
            unit(parts[0], 255.0)?,
            unit(parts[1], 255.0)?,
            unit(parts[2], 255.0)?,
            alpha,
        )),
        "hsl" | "hsla" => {
            let hue = parts[0].trim_end_matches("deg").parse::<f64>().ok()?;
            let sat = unit(parts[1].strip_suffix('%')?, 100.0)?;
            let light = unit(parts[2].strip_suffix('%')?, 100.0)?;
            let (r, g, b) = hsl_to_rgb(hue.rem_euclid(360.0), sat, light);
            Some((r, g, b, alpha))
        }
        _ => None,
    }
}

fn parse_hex(hex: &str) -> Option<(f64, f64, f64, f64)> {
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize| {
        u8::from_str_radix(&hex[i..i + 1], 16)
            .ok()
            .map(|v| f64::from(v * 17) / 255.0)
    };
    let byte = |i: usize| {
        u8::from_str_radix(&hex[i..i + 2], 16)
            .ok()
            .map(|v| f64::from(v) / 255.0)
    };
    match hex.len() {
        3 => Some((digit(0)?, digit(1)?, digit(2)?, 1.0)),
        4 => Some((digit(0)?, digit(1)?, digit(2)?, digit(3)?)),
        6 => Some((byte(0)?, byte(2)?, byte(4)?, 1.0)),
        8 => Some((byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
        _ => None,
    }
}

// A number on a 0..scale range, or a percentage. Returns a value in 0..1.
fn unit(s: &str, scale: f64) -> Option<f64> {
    let v = match s.strip_suffix('%') {
        Some(p) => p.trim().parse::<f64>().ok()? / 100.0,
        None => s.parse::<f64>().ok()? / scale,
    };
    (0.0..=1.0).contains(&v).then_some(v)
}

fn hsl_to_rgb(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

/// Rough guess that a string is source code or a shell command, to show it in a monospaced font.
pub fn looks_like_code(s: &str) -> bool {
    let lines: Vec<&str> = s
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(40)
        .collect();
    if lines.is_empty() {
        return false;
    }
    let structural = lines
        .iter()
        .filter(|l| {
            let t = l.trim_end();
            t.ends_with(';')
                || t.ends_with('{')
                || t.ends_with('}')
                || t.ends_with("=>")
                || t.ends_with("->")
        })
        .count();
    let indented = lines
        .iter()
        .filter(|l| l.starts_with("  ") || l.starts_with('\t'))
        .count();
    if lines.len() > 1
        && (structural * 3 >= lines.len() || (indented * 2 >= lines.len() && structural > 0))
    {
        return true;
    }
    const STARTS: [&str; 22] = [
        "const ",
        "let ",
        "var ",
        "fn ",
        "def ",
        "function ",
        "import ",
        "from ",
        "class ",
        "pub ",
        "#include",
        "select ",
        "insert ",
        "update ",
        "curl ",
        "git ",
        "npm ",
        "cargo ",
        "sudo ",
        "docker ",
        "brew ",
        "cd ",
    ];
    let first = lines[0].trim_start().to_ascii_lowercase();
    // A keyword alone also starts plain sentences ("let me know"), so require a code-like symbol too.
    const SYMBOLS: [&str; 9] = ["=", "(", "{", ";", " -", "/", "::", "<", "|"];
    lines.len() <= 3
        && (STARTS.iter().any(|p| first.starts_with(p)) || first.starts_with('$'))
        && SYMBOLS.iter().any(|sym| first.contains(sym))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Query {
    /// Empty means every kind.
    pub kinds: Vec<Kind>,
    pub pinned: bool,
    /// Lowercase fragment of the source app name.
    pub app: Option<String>,
    /// Free text, already folded by the caller.
    pub text: String,
}

/// Splits a search string into @ filters and free text.
pub fn parse_query(input: &str) -> Query {
    let mut q = Query::default();
    let mut words = Vec::new();
    for token in input.split_whitespace() {
        let Some(tag) = token.strip_prefix('@') else {
            words.push(token);
            continue;
        };
        let kind = match tag.to_lowercase().as_str() {
            "text" | "txt" => Some(Kind::Text),
            "link" | "links" | "url" => Some(Kind::Link),
            "color" | "colors" | "colour" => Some(Kind::Color),
            "image" | "images" | "img" => Some(Kind::Image),
            "file" | "files" => Some(Kind::Files),
            "pin" | "pinned" => {
                q.pinned = true;
                continue;
            }
            "" => continue,
            other => {
                q.app = Some(other.to_string());
                continue;
            }
        };
        if let Some(kind) = kind
            && !q.kinds.contains(&kind)
        {
            q.kinds.push(kind);
        }
    }
    q.text = words.join(" ");
    q
}

pub fn rel_time(now: f64, ts: f64) -> String {
    let secs = (now - ts).max(0.0) as u64;
    match secs {
        0..=44 => "Just now".to_string(),
        45..=3599 => format!("{} min ago", (secs / 60).max(1)),
        3600..=86_399 => format!("{} hr ago", secs / 3600),
        86_400..=172_799 => "Yesterday".to_string(),
        172_800..=2_591_999 => format!("{} days ago", secs / 86_400),
        2_592_000..=31_535_999 => format!("{} mo ago", secs / 2_592_000),
        _ => format!("{} yr ago", secs / 31_536_000),
    }
}

pub fn fmt_bytes(n: u64) -> String {
    match n {
        0..=999 => format!("{n} bytes"),
        1_000..=999_999 => format!("{} KB", (n + 500) / 1_000),
        1_000_000..=999_999_999 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.1} GB", n as f64 / 1e9),
    }
}

/// Takes apart the paths of a Files item, which a line break separates. A name may contain line
/// breaks itself, but only a new path begins with a slash after one.
pub fn split_paths(text: &str) -> Vec<&str> {
    let mut paths = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices("\n/") {
        paths.push(&text[start..at]);
        start = at + 1;
    }
    paths.push(&text[start..]);
    paths.retain(|path| !path.is_empty());
    paths
}

/// FNV-1a over the data. Blobs above a megabyte, which is more than any text in the history, are
/// sampled at both ends, with the length mixed in.
pub fn content_hash(tag: u8, data: &[u8]) -> i64 {
    const WINDOW: usize = 512 * 1024;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(&[tag]);
    feed(&(data.len() as u64).to_le_bytes());
    if data.len() <= 2 * WINDOW {
        feed(data);
    } else {
        feed(&data[..WINDOW]);
        feed(&data[data.len() - WINDOW..]);
    }
    h as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_break_in_a_file_name_does_not_split_it() {
        let paths = [
            "/a/two\n\nbreaks.txt",
            "/b/Icon\r",
            "/b/plain.txt",
            "/c/end\n",
        ];
        assert_eq!(split_paths(&paths.join("\n")), paths);
        assert_eq!(split_paths("/one"), ["/one"]);
        assert_eq!(split_paths(""), [""; 0]);
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.005
    }

    #[test]
    fn hex_colors() {
        let (r, g, b, a) = parse_color("#4A90D9").unwrap();
        assert!(
            close(r, 74.0 / 255.0)
                && close(g, 144.0 / 255.0)
                && close(b, 217.0 / 255.0)
                && close(a, 1.0)
        );
        assert_eq!(parse_color("#fff"), Some((1.0, 1.0, 1.0, 1.0)));
        let (_, _, _, a) = parse_color(" #00000080 ").unwrap();
        assert!(close(a, 128.0 / 255.0));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#ggg"), None);
        assert_eq!(parse_color("FF0000"), None);
    }

    #[test]
    fn functional_colors() {
        let (r, g, b, a) = parse_color("rgb(74, 144, 217)").unwrap();
        assert!(close(r, 0.29) && close(g, 0.565) && close(b, 0.851) && close(a, 1.0));
        let (_, _, _, a) = parse_color("rgba(0,0,0,0.5)").unwrap();
        assert!(close(a, 0.5));
        let (_, _, _, a) = parse_color("rgb(74 144 217 / 50%)").unwrap();
        assert!(close(a, 0.5));
        // hsl(210, 65%, 57%) is the same blue as #4A90D9 within rounding.
        let (r, g, b, _) = parse_color("hsl(210, 65%, 57%)").unwrap();
        assert!(
            close(r, 0.2905) && close(g, 0.57) && close(b, 0.8495),
            "{r} {g} {b}"
        );
        assert_eq!(parse_color("rgb(300, 0, 0)"), None);
        assert_eq!(parse_color("rgb(1, 2)"), None);
        assert_eq!(parse_color("hsl(210, 65, 57)"), None);
        assert_eq!(parse_color("call(1, 2, 3)"), None);
    }

    #[test]
    fn links() {
        assert!(is_link("https://www.tryonenotch.com/vi/features"));
        assert!(is_link("  http://localhost:3000/a?b=c  "));
        assert!(is_link("www.example.com"));
        assert!(is_link("mailto:someone@example.com"));
        assert!(!is_link("https://example.com and more"));
        assert!(!is_link("note: see https://example.com"));
        assert!(!is_link("javascript://alert(1)"));
        assert!(!is_link("www."));
        assert_eq!(
            link_host("https://www.metmuseum.org/art/collection"),
            "metmuseum.org"
        );
        assert_eq!(link_host("http://localhost:3000?x=1"), "localhost:3000");
    }

    #[test]
    fn classify() {
        assert_eq!(classify_text("#1F4E79"), Kind::Color);
        assert_eq!(classify_text("https://example.com"), Kind::Link);
        assert_eq!(classify_text("Meet at 12 Rue des Lilas"), Kind::Text);
    }

    #[test]
    fn code_guess() {
        assert!(looks_like_code(
            "const palette = {\n  ink: \"#1F4E79\",\n};"
        ));
        assert!(looks_like_code("git status -sb"));
        assert!(looks_like_code("fn main() {\n    println!(\"hi\");\n}"));
        assert!(!looks_like_code(
            "Palette for the autumn set: Hokusai's Prussian blue"
        ));
        assert!(!looks_like_code(
            "Xin chào,\n\nHẹn gặp bạn lúc 7 giờ tối nay nhé!"
        ));
        assert!(!looks_like_code("Let me know when you are free"));
        assert!(looks_like_code("let total = items.len();"));
    }

    #[test]
    fn queries() {
        let q = parse_query("@image @chrome  sunset  photo");
        assert_eq!(q.kinds, vec![Kind::Image]);
        assert_eq!(q.app.as_deref(), Some("chrome"));
        assert_eq!(q.text, "sunset photo");
        assert!(!q.pinned);

        let q = parse_query("@link @file @pin");
        assert_eq!(q.kinds, vec![Kind::Link, Kind::Files]);
        assert!(q.pinned);
        assert_eq!(q.text, "");

        assert_eq!(
            parse_query("  plain words "),
            Query {
                text: "plain words".into(),
                ..Query::default()
            }
        );
        assert_eq!(parse_query("@"), Query::default());
    }

    #[test]
    fn display_strings() {
        assert_eq!(rel_time(1000.0, 990.0), "Just now");
        assert_eq!(rel_time(1000.0, 880.0), "2 min ago");
        assert_eq!(rel_time(10_000.0, 2_000.0), "2 hr ago");
        assert_eq!(rel_time(200_000.0, 100_000.0), "Yesterday");
        assert_eq!(rel_time(1_000_000.0, 100_000.0), "10 days ago");
        assert_eq!(rel_time(5.0, 9.0), "Just now");
        assert_eq!(fmt_bytes(142), "142 bytes");
        assert_eq!(fmt_bytes(79_400), "79 KB");
        assert_eq!(fmt_bytes(2_340_000), "2.3 MB");
    }

    #[test]
    fn hashes() {
        assert_eq!(content_hash(0, b"abc"), content_hash(0, b"abc"));
        assert_ne!(content_hash(0, b"abc"), content_hash(1, b"abc"));
        assert_ne!(content_hash(0, b"abc"), content_hash(0, b"abd"));
        // One digit in the middle of a long configuration file.
        let long = vec![7u8; 1_000_000];
        let mut edited = long.clone();
        edited[500_000] = 8;
        assert_ne!(content_hash(0, &long), content_hash(0, &edited));
        let big_a = vec![7u8; 1_600_000];
        let mut big_b = big_a.clone();
        big_b[1_599_999] = 8;
        assert_ne!(content_hash(3, &big_a), content_hash(3, &big_b));
        assert_ne!(content_hash(3, &big_a), content_hash(3, &big_a[1..]));
    }
}
