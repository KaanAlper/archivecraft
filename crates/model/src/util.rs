//! Small helpers: name patterns, safe paths, readable sizes and dates.

use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `*` and `?` matching, ASCII case-insensitive.
pub fn wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Split a list typed by a person ("*.jpg *.png; notes*") into patterns.
pub fn parse_patterns(s: &str) -> Vec<String> {
    s.split(|c: char| c.is_whitespace() || c == ';' || c == ',').filter(|p| !p.is_empty()).map(|p| p.to_string()).collect()
}

pub fn join_patterns(p: &[String]) -> String {
    p.join(" ")
}

/// A pattern with a `/` matches the whole archive path, otherwise just the last name.
pub fn matches_any(patterns: &[String], path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    patterns.iter().any(|p| {
        let p = p.replace('\\', "/");
        if p.contains('/') { wildcard(&p, path) } else { wildcard(&p, name) }
    })
}

/// Turn an archive item name into a relative path that stays inside the destination folder.
/// Returns `None` (the item is refused) for absolute paths (leading `/` or `\`, or a drive
/// letter such as `C:`), for any `..` that would climb above the destination, for NUL bytes,
/// and for names that are empty after cleaning. A `..` that stays inside (`a/../b`) is resolved.
pub fn safe_relative(name: &str) -> Option<PathBuf> {
    if name.contains('\0') {
        return None;
    }
    let cleaned = name.replace('\\', "/");
    if cleaned.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for (i, part) in cleaned.split('/').enumerate() {
        let b = part.as_bytes();
        if i == 0 && b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
            return None; // drive letter
        }
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    let mut out = PathBuf::new();
    for p in &parts {
        out.push(p);
    }
    // Double-check with the platform's own parser.
    if out.as_os_str().is_empty() || out.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(out)
}

/// `name.txt` → `name (2).txt`, `name (3).txt`, … whichever does not exist yet.
pub fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    for n in 2..100_000 {
        let p = parent.join(format!("{stem} ({n}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    path.to_path_buf()
}

/// "1.4 MB" style, or exact digits with thin grouping.
/// How numbers and dates are written for the person's language and region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocaleStyle {
    /// Thousands separator: `,` (English), `.` (Turkish, German…), or a space (French, Russian…).
    pub group: char,
    /// Decimal mark: `.` or `,`.
    pub decimal: char,
    pub date: DateOrder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateOrder {
    /// 2026-11-25
    Iso,
    /// 25.11.2026
    DayDot,
    /// 25/11/2026
    DaySlash,
    /// 11/25/2026
    MonthSlash,
}

impl LocaleStyle {
    pub const ENGLISH_ISO: LocaleStyle = LocaleStyle { group: ',', decimal: '.', date: DateOrder::Iso };

    /// The style for a POSIX locale name such as `tr_TR.UTF-8`, `en_US`, `de_DE@euro`.
    pub fn for_locale(name: &str) -> LocaleStyle {
        let base = name.split(['.', '@']).next().unwrap_or("");
        let lang = base.split(['_', '-']).next().unwrap_or("").to_ascii_lowercase();
        let region = base.split(['_', '-']).nth(1).unwrap_or("").to_ascii_uppercase();
        let (group, decimal) = match lang.as_str() {
            "tr" | "de" | "es" | "it" | "pt" | "nl" | "id" | "da" | "el" | "ro" | "hr" | "sl" | "sr" | "vi" | "is" => ('.', ','),
            "fr" | "ru" | "pl" | "cs" | "sk" | "sv" | "nb" | "nn" | "no" | "fi" | "hu" | "uk" | "bg" | "lt" | "lv" | "et" | "be" | "kk" => {
                ('\u{202F}', ',')
            }
            _ => (',', '.'),
        };
        let date = match lang.as_str() {
            "tr" | "de" | "ru" | "pl" | "cs" | "sk" | "fi" | "nb" | "nn" | "no" | "da" | "uk" | "bg" | "hr" | "sl" | "sr" | "ro" | "lv" | "et"
            | "be" | "kk" | "is" => DateOrder::DayDot,
            "fr" | "es" | "it" | "pt" | "el" | "vi" | "id" => DateOrder::DaySlash,
            "en" if region == "US" => DateOrder::MonthSlash,
            "en" if ["GB", "AU", "NZ", "IE", "IN", "ZA"].contains(&region.as_str()) => DateOrder::DaySlash,
            _ => DateOrder::Iso,
        };
        LocaleStyle { group, decimal, date }
    }

    /// This computer's style, from `LC_ALL`, then `LC_TIME`/`LC_NUMERIC`, then `LANG`.
    pub fn system() -> LocaleStyle {
        static STYLE: std::sync::OnceLock<LocaleStyle> = std::sync::OnceLock::new();
        *STYLE.get_or_init(|| {
            let get = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty() && v != "C" && v != "POSIX");
            let numbers = get("LC_ALL").or_else(|| get("LC_NUMERIC")).or_else(|| get("LANG")).unwrap_or_default();
            let dates = get("LC_ALL").or_else(|| get("LC_TIME")).or_else(|| get("LANG")).unwrap_or_default();
            let n = LocaleStyle::for_locale(&numbers);
            LocaleStyle { date: LocaleStyle::for_locale(&dates).date, ..n }
        })
    }
}

pub fn human_size(bytes: u64, exact: bool) -> String {
    human_size_in(bytes, exact, LocaleStyle::system())
}

pub fn human_size_in(bytes: u64, exact: bool, style: LocaleStyle) -> String {
    if exact {
        return group_digits_in(bytes, style);
    }
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 { format!("{bytes} B") } else { format!("{} {}", format!("{v:.1}").replace('.', &style.decimal.to_string()), UNITS[u]) }
}

pub fn group_digits(n: u64) -> String {
    group_digits_in(n, LocaleStyle::system())
}

pub fn group_digits_in(n: u64, style: LocaleStyle) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(style.group);
        }
        out.push(c);
    }
    out
}

/// Parse "700m", "4.5 GB", "100k", "12345" into bytes.
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().to_lowercase().replace(' ', "");
    if s.is_empty() {
        return None;
    }
    let idx = s.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(s.len());
    let (num, unit) = s.split_at(idx);
    let v: f64 = num.parse().ok()?;
    let mul: f64 = match unit.trim_end_matches('b').trim_end_matches('i') {
        "" => 1.0,
        "k" => 1024.0,
        "m" => 1024.0 * 1024.0,
        "g" => 1024.0 * 1024.0 * 1024.0,
        "t" => 1024f64.powi(4),
        _ => return None,
    };
    let bytes = (v * mul).round();
    if bytes < 1.0 { None } else { Some(bytes as u64) }
}

pub fn format_time(t: Option<SystemTime>, seconds: bool) -> String {
    format_time_in(t, seconds, LocaleStyle::system())
}

pub fn format_time_in(t: Option<SystemTime>, seconds: bool, style: LocaleStyle) -> String {
    let Some(t) = t else { return String::new() };
    let dt: chrono::DateTime<chrono::Local> = t.into();
    let date = match style.date {
        DateOrder::Iso => "%Y-%m-%d",
        DateOrder::DayDot => "%d.%m.%Y",
        DateOrder::DaySlash => "%d/%m/%Y",
        DateOrder::MonthSlash => "%m/%d/%Y",
    };
    let time = if seconds { "%H:%M:%S" } else { "%H:%M" };
    dt.format(&format!("{date} {time}")).to_string()
}

pub fn unix_secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn from_unix_secs(s: i64) -> Option<SystemTime> {
    if s >= 0 { UNIX_EPOCH.checked_add(Duration::from_secs(s as u64)) } else { UNIX_EPOCH.checked_sub(Duration::from_secs(s.unsigned_abs())) }
}

/// A friendly file type text from the name.
pub fn type_label(name: &str, is_dir: bool) -> String {
    if is_dir {
        return "Folder".into();
    }
    if let Some(f) = crate::format::Format::from_name(name) {
        return format!("{} package", f.label());
    }
    match Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()) {
        Some(e) => {
            let kind = match e.as_str() {
                "txt" | "md" | "log" => "Text",
                "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "ico" => "Picture",
                "mp3" | "ogg" | "flac" | "wav" => "Sound",
                "mp4" | "mkv" | "webm" | "avi" => "Video",
                "pdf" => "PDF document",
                "rs" | "c" | "h" | "py" | "js" | "ts" | "toml" | "json" | "yaml" | "yml" | "xml" | "html" | "css" => "Source text",
                "exe" | "dll" | "so" | "dylib" | "bin" => "Program file",
                "par2" => "Recovery data",
                _ => "",
            };
            if kind.is_empty() { format!("{} file", e.to_uppercase()) } else { kind.to_string() }
        }
        None => "File".into(),
    }
}

/// `"x.zip.001"` → `"x.zip"`; other names unchanged.
pub fn strip_volume_suffix(name: &str) -> &str {
    if name.len() > 4 && name.is_char_boundary(name.len() - 4) {
        let (head, tail) = name.split_at(name.len() - 4);
        if tail.starts_with('.') && tail[1..].bytes().all(|b| b.is_ascii_digit()) {
            return head;
        }
    }
    name
}

pub fn is_first_volume(path: &Path) -> bool {
    path.to_string_lossy().ends_with(".001")
}

pub fn part_name(base: &Path, index: usize) -> PathBuf {
    PathBuf::from(format!("{}.{:03}", base.display(), index))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wildcards() {
        assert!(wildcard("*.TXT", "notes.txt"));
        assert!(wildcard("a?c", "abc"));
        assert!(!wildcard("*.zip", "a.zipx"));
        assert!(matches_any(&["docs/*.md".into()], "docs/x.md"));
        assert!(!matches_any(&["docs/*.md".into()], "x.md"));
    }
    #[test]
    fn safe_paths() {
        assert_eq!(safe_relative("a/b.txt"), Some(PathBuf::from("a").join("b.txt")));
        assert_eq!(safe_relative("/abs/file"), None);
        assert_eq!(safe_relative("\\\\server\\share"), None);
        assert_eq!(safe_relative("../../up"), None);
        assert_eq!(safe_relative("a/../../up"), None);
        assert_eq!(safe_relative("a/.."), None);
        assert_eq!(safe_relative("a/../b.txt"), Some(PathBuf::from("b.txt")));
        assert_eq!(safe_relative("./a/./b"), Some(PathBuf::from("a").join("b")));
        assert_eq!(safe_relative("C:\\win\\x"), None);
        assert_eq!(safe_relative("c:x"), None);
        assert_eq!(safe_relative(""), None);
    }
    #[test]
    fn sizes() {
        assert_eq!(parse_size("700m"), Some(700 * 1024 * 1024));
        assert_eq!(parse_size("1.5 KB"), Some(1536));
        let en = LocaleStyle::ENGLISH_ISO;
        assert_eq!(group_digits_in(78483, en), "78,483");
        assert_eq!(human_size_in(2048, false, en), "2.0 KB");
        let tr = LocaleStyle::for_locale("tr_TR.UTF-8");
        assert_eq!(group_digits_in(78483, tr), "78.483");
        assert_eq!(human_size_in(1638, false, tr), "1,6 KB");
        assert_eq!(tr.date, DateOrder::DayDot);
        assert_eq!(LocaleStyle::for_locale("en_US.UTF-8").date, DateOrder::MonthSlash);
        assert_eq!(LocaleStyle::for_locale("en_GB").date, DateOrder::DaySlash);
        assert_eq!(LocaleStyle::for_locale(""), en);
    }
    #[test]
    fn volume_suffix_utf8() {
        assert_eq!(strip_volume_suffix("x.zip.001"), "x.zip");
        assert_eq!(strip_volume_suffix("arşiv.zip.001"), "arşiv.zip");
        // Multi-byte character straddling `len() - 4` must not panic.
        assert_eq!(strip_volume_suffix("abc툖xy"), "abc툖xy");
        assert_eq!(strip_volume_suffix("arşiv.z"), "arşiv.z");
    }
}
