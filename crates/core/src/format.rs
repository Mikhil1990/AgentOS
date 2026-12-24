//! How results show sizes and sort files into types (01, 06).

/// Does a path match a `type` value of files.find (01)?
pub fn is_type(path: &str, dir: bool, t: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let list: &[&str] = match t {
        "folder" => return dir,
        "document" => &["pdf", "odt", "ods", "odp", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "rtf", "csv"],
        "image" => &["jpg", "jpeg", "png", "gif", "webp", "svg", "heic", "bmp"],
        "audio" => &["mp3", "flac", "ogg", "wav", "m4a", "opus"],
        "video" => &["mp4", "mkv", "webm", "avi", "mov"],
        "archive" => &["zip", "tar", "gz", "xz", "tgz", "bz2", "7z", "zst"],
        _ => return true,
    };
    !dir && list.contains(&ext.as_str())
}

/// Bytes as `118KB`, `2.3GB` (steps of 1000).
pub fn fmt_size(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{b}B")
    } else if v < 10.0 && (v * 10.0).round() % 10.0 != 0.0 {
        format!("{v:.1}{}", UNITS[i])
    } else {
        format!("{}{}", v.round(), UNITS[i])
    }
}
