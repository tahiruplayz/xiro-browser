//! File-name safety for downloads.

use std::path::{Path, PathBuf};

/// Extensions that can run code when opened.
const DANGEROUS: &[&str] = &[
    "exe", "msi", "msp", "msix", "appx", "appxbundle", "msixbundle", "bat", "cmd", "com", "scr", "pif", "cpl",
    "msc", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "wsc", "hta", "jar", "reg", "lnk", "inf",
    "scf", "url", "gadget", "application", "chm", "iso", "img", "vhd", "vhdx", "dll", "sys", "diagcab",
    "library-ms", "search-ms", "settingcontent-ms",
];

const RESERVED: &[&str] = &[
    "con", "prn", "aux", "nul", "com0", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9",
    "lpt0", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// A valid Windows file name (never a path).
pub fn sanitize_file_name(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c })
        // Right-to-left override characters can disguise extensions.
        .filter(|c| !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}'))
        .collect();
    let mut cleaned = cleaned.trim().trim_end_matches(['.', ' ']).trim_start_matches('.').to_string();
    if cleaned.is_empty() {
        cleaned = "download".into();
    }
    let stem = cleaned.split('.').next().unwrap_or("").to_ascii_lowercase();
    if RESERVED.contains(&stem.trim_end()) {
        cleaned = format!("_{cleaned}");
    }
    if cleaned.chars().count() > 200 {
        let (stem, ext) = split_extension(&cleaned);
        let ext: String = ext.chars().take(20).collect();
        let stem: String = stem.chars().take(200 - ext.chars().count() - 1).collect();
        cleaned = if ext.is_empty() { stem } else { format!("{stem}.{ext}") };
    }
    cleaned
}

fn split_extension(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem, ext),
        _ => (name, ""),
    }
}

pub fn is_dangerous(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or("").trim_end_matches(['.', ' ']);
    let (_, ext) = split_extension(name);
    DANGEROUS.contains(&ext.to_ascii_lowercase().as_str())
}

/// `dir/name`, or `dir/stem (n).ext` if that exists (or `taken` says so).
pub fn unique_path(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let name = sanitize_file_name(name);
    let candidate = dir.join(&name);
    if !candidate.exists() && !taken(&candidate) {
        return candidate;
    }
    let (stem, ext) = split_extension(&name);
    for n in 1..10_000 {
        let next = if ext.is_empty() { format!("{stem} ({n})") } else { format!("{stem} ({n}).{ext}") };
        let candidate = dir.join(next);
        if !candidate.exists() && !taken(&candidate) {
            return candidate;
        }
    }
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes() {
        assert_eq!(sanitize_file_name("..\\..\\evil.exe"), "evil.exe");
        assert_eq!(sanitize_file_name("a<b>:c?.txt"), "a_b__c_.txt");
        assert_eq!(sanitize_file_name("  report.pdf.  "), "report.pdf");
        assert_eq!(sanitize_file_name("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_file_name(""), "download");
        assert_eq!(sanitize_file_name("..."), "download");
        assert_eq!(sanitize_file_name("gpj\u{202e}.exe"), "gpj.exe");
        let long = format!("{}.tar.gz", "x".repeat(400));
        let short = sanitize_file_name(&long);
        assert!(short.chars().count() <= 200 && short.ends_with(".gz"));
    }

    #[test]
    fn dangerous_types() {
        for name in ["a.exe", "C:\\x\\Setup.MSI", "run.bat.", "x.pdf.js"] {
            assert!(is_dangerous(name), "{name}");
        }
        for name in ["a.pdf", "exe", "photo.jpg", "a.exe.txt"] {
            assert!(!is_dangerous(name), "{name}");
        }
    }

    #[test]
    fn unique_names() {
        let dir = std::env::temp_dir().join(format!("xiro-dl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("f.zip"), b"").unwrap();
        let p = unique_path(&dir, "f.zip", |p| p.ends_with("f (1).zip"));
        assert_eq!(p, dir.join("f (2).zip"));
        assert_eq!(unique_path(&dir, "new", |_| false), dir.join("new"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
