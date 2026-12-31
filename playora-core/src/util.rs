use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::sync::LazyLock;

static HOME_DIR: LazyLock<Option<String>> =
    LazyLock::new(|| dirs::home_dir().and_then(|home| home.to_str().map(|home| home.to_string())));

pub fn sanitize_path(path: impl AsRef<Path>) -> String {
    let raw = path.as_ref().to_string_lossy().into_owned();
    HOME_DIR
        .as_deref()
        .map(|home| raw.replacen(home, "~", 1))
        .unwrap_or(raw)
}

pub fn sanitize_url(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(parsed) => {
            let host = parsed.host_str().unwrap_or("unknown");
            let scheme = parsed.scheme();
            if host.is_empty() {
                "[redacted]".to_string()
            } else if let Some(port) = parsed.port() {
                format!("{scheme}://{host}:{port}")
            } else {
                format!("{scheme}://{host}")
            }
        }
        Err(_) => {
            let lower = raw.to_ascii_lowercase();
            if let Some(idx) = lower.find("://") {
                let scheme = &raw[..idx];
                let rest = &raw[idx + 3..];
                let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                let mut host = &rest[..host_end];
                if let Some(at_idx) = host.rfind('@') {
                    host = &host[at_idx + 1..];
                }
                if host.is_empty() {
                    "[redacted]".to_string()
                } else {
                    format!("{scheme}://{host}")
                }
            } else {
                "[redacted]".to_string()
            }
        }
    }
}

/// Keep the provider's error wording while removing URLs, credentials and
/// tokens. Never log unredacted reqwest errors to the CLI report.
pub fn sanitize_error(raw: &str) -> String {
    raw.split_whitespace().take(100).map(|word| {
        let lower = word.to_ascii_lowercase();
        if let Some(at) = lower.find("https://").or_else(|| lower.find("http://")) {
            let prefix = &word[..at];
            let url = word[at..].trim_end_matches([')', ']', ',', '.', '"', '\'']);
            return format!("{prefix}{}", sanitize_url(url));
        }
        if lower.contains("token=") || lower.contains("apikey=")
            || lower.contains("password=") || lower.contains("secret=")
            || lower.contains("api_key=")
        {
            return "[redacted]".to_string();
        }
        word.to_string()
    }).collect::<Vec<_>>().join(" ")
}

pub fn parse_duration_seconds(raw: &str) -> Option<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.contains(':') {
        let mut parts = trimmed.split(':').rev();
        let secs = parts.next()?.trim().parse::<u64>().ok()?;
        let mins = parts.next().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
        let hrs = parts.next().and_then(|s| s.trim().parse::<u64>().ok()).unwrap_or(0);
        return Some(hrs * 3600 + mins * 60 + secs);
    }
    let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
    let val = digits.parse::<u64>().ok()?;
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains('h') {
        Some(val * 3600)
    } else if lower.contains('m') || val < 600 {
        Some(val * 60)
    } else {
        Some(val)
    }
}

pub fn format_duration(seconds: u64) -> String {
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn sanitize_language_label(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control() && (*c as u32) < 0x1F000)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn compute_sha256(path: &Path) -> Result<String, String> {
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("failed to open file for hashing: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    loop {
        let bytes_read = file
            .read(&mut buffer)
            .map_err(|e| format!("failed to read file for hashing: {e}"))?;
        if bytes_read == 0 {
            break;
        }
        hasher.update(&buffer[..bytes_read]);
    }
    let hash = hasher.finalize();
    let mut hex_str = String::with_capacity(hash.len() * 2);
    for byte in hash {
        use std::fmt::Write;
        let _ = write!(hex_str, "{byte:02x}");
    }
    Ok(hex_str)
}

pub fn parse_sha256sums(content: &str, expected_filename: &str) -> Result<String, String> {
    let target = expected_filename.trim();
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = match parts.next() {
            Some(h) if h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()) => h,
            _ => continue,
        };
        let filename_part = match parts.next() {
            Some(f) => f.trim_start_matches('*'),
            None => continue,
        };
        if filename_part == target || filename_part == format!("./{target}") {
            return Ok(hash.to_ascii_lowercase());
        }
    }
    Err(format!(
        "checksum for {expected_filename} not found in SHA256SUMS"
    ))
}

pub fn verify_checksum(
    file_path: &Path,
    sha256sums_content: &str,
    expected_filename: &str,
) -> Result<(), String> {
    let expected_hash = parse_sha256sums(sha256sums_content, expected_filename)?;
    let actual_hash = compute_sha256(file_path)?;
    if actual_hash.to_ascii_lowercase() != expected_hash {
        return Err(format!(
            "checksum mismatch for {expected_filename}: expected {expected_hash}, got {actual_hash}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn test_sanitize_url_cases() {
        assert_eq!(
            sanitize_url("https://user:pass@example.com:8080/path?token=1#a"),
            "https://example.com:8080"
        );
        assert_eq!(sanitize_url("not_a_url"), "[redacted]");
        assert_eq!(sanitize_error("request https://user:pass@example.com/stream?token=abc failed"),
            "request https://example.com failed");
        assert_eq!(sanitize_error("HTTP 403"), "HTTP 403");
    }

    #[test]
    fn test_verify_checksum() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"hello world\n").unwrap();
        let sha_file =
            "a948904f2f0f479b8f8197694b30184b0d2ed1c1cd2a1ec0fb85d299a192a447  test.tar.gz\n";
        assert!(verify_checksum(file.path(), sha_file, "test.tar.gz").is_ok());
        assert!(verify_checksum(file.path(), sha_file, "wrong.tar.gz").is_err());
    }
}
