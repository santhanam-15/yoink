#[derive(Debug, Clone, PartialEq)]
pub struct ProgressUpdate {
    pub percent: f64,
    pub speed_bytes_per_sec: u64,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

fn parse_opt_bytes(s: Option<&&str>) -> Option<u64> {
    s.and_then(|v| v.trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
        .map(|v| v as u64)
}

/// Parses a structured yt-dlp progress line emitted via:
/// `--progress-template "download:FLUX_PROG|%(progress._percent_str)s|%(progress.speed)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s"`
pub fn parse_progress_line(line: &str) -> Option<ProgressUpdate> {
    let trimmed = line.trim();
    if !trimmed.starts_with("FLUX_PROG|") {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('|').collect();
    if parts.len() < 3 {
        return None;
    }

    let downloaded_bytes = parse_opt_bytes(parts.get(3));
    let total_bytes = parse_opt_bytes(parts.get(4)).or_else(|| parse_opt_bytes(parts.get(5)));

    let pct_str = parts[1].trim().trim_end_matches('%');
    let percent = match pct_str.parse::<f64>() {
        Ok(v) if v.is_finite() => v.clamp(0.0, 100.0),
        _ => match (downloaded_bytes, total_bytes) {
            (Some(dl), Some(tot)) if tot > 0 => ((dl as f64 / tot as f64) * 100.0).clamp(0.0, 100.0),
            _ => return None,
        },
    };

    let speed_bytes_per_sec = parts[2]
        .trim()
        .parse::<f64>()
        .map(|s| s.max(0.0) as u64)
        .unwrap_or(0);

    Some(ProgressUpdate {
        percent,
        speed_bytes_per_sec,
        downloaded_bytes,
        total_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_progress_line() {
        let upd = parse_progress_line("FLUX_PROG| 42.5%|1572864.0").unwrap();
        assert!((upd.percent - 42.5).abs() < 0.01);
        assert_eq!(upd.speed_bytes_per_sec, 1_572_864);
        assert_eq!(upd.downloaded_bytes, None);
        assert_eq!(upd.total_bytes, None);
    }

    #[test]
    fn parses_progress_with_byte_totals() {
        let upd = parse_progress_line("FLUX_PROG| 50.0%|2097152.0|26214400|NA|52428800").unwrap();
        assert!((upd.percent - 50.0).abs() < 0.01);
        assert_eq!(upd.downloaded_bytes, Some(26_214_400));
        assert_eq!(upd.total_bytes, Some(52_428_800));
    }

    #[test]
    fn ignores_non_progress_lines() {
        assert!(parse_progress_line("[download] Destination: out.mp4").is_none());
        assert!(parse_progress_line("FLUX_PROG|only_one").is_none());
        assert!(parse_progress_line("FLUX_PROG|NA|NA|NA|NA|NA").is_none());
    }
}

