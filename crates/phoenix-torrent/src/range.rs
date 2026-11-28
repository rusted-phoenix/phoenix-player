//! HTTP `Range` header parsing (single range only, which is what players send).

/// A resolved, inclusive byte range within a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteRange {
    /// First byte.
    pub start: u64,
    /// Last byte (inclusive).
    pub end: u64,
}

impl ByteRange {
    /// Number of bytes in the range.
    pub fn len(&self) -> u64 {
        self.end - self.start + 1
    }

    /// Never true for a resolved range; here for clippy's `len_without_is_empty`.
    pub fn is_empty(&self) -> bool {
        false
    }
}

/// Parses `bytes=START-`, `bytes=START-END` or `bytes=-SUFFIX` against a file
/// of `len` bytes.
///
/// Returns `Ok(None)` when there's no usable range (serve the whole file),
/// `Err(())` when the range is unsatisfiable (answer 416).
#[allow(clippy::result_unit_err)]
pub fn parse_range(header: &str, len: u64) -> Result<Option<ByteRange>, ()> {
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        return Ok(None);
    };
    // Multiple ranges: players don't use them; serve the first one.
    let spec = spec.split(',').next().unwrap_or("").trim();
    let Some((a, b)) = spec.split_once('-') else {
        return Ok(None);
    };
    let (a, b) = (a.trim(), b.trim());
    if len == 0 {
        return Err(());
    }
    let last = len - 1;
    let range = if a.is_empty() {
        // Suffix: last N bytes.
        let n: u64 = b.parse().map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        ByteRange {
            start: len.saturating_sub(n),
            end: last,
        }
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        if start > last {
            return Err(());
        }
        let end = if b.is_empty() {
            last
        } else {
            b.parse::<u64>().map_err(|_| ())?.min(last)
        };
        if end < start {
            return Err(());
        }
        ByteRange { start, end }
    };
    Ok(Some(range))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(start: u64, end: u64) -> Result<Option<ByteRange>, ()> {
        Ok(Some(ByteRange { start, end }))
    }

    #[test]
    fn open_ended() {
        assert_eq!(parse_range("bytes=100-", 1000), r(100, 999));
        assert_eq!(parse_range("bytes=0-", 1000), r(0, 999));
    }

    #[test]
    fn closed_and_clamped() {
        assert_eq!(parse_range("bytes=10-19", 1000), r(10, 19));
        assert_eq!(parse_range("bytes=990-5000", 1000), r(990, 999));
    }

    #[test]
    fn suffix() {
        assert_eq!(parse_range("bytes=-100", 1000), r(900, 999));
        assert_eq!(parse_range("bytes=-5000", 1000), r(0, 999));
    }

    #[test]
    fn unsatisfiable() {
        assert_eq!(parse_range("bytes=1000-", 1000), Err(()));
        assert_eq!(parse_range("bytes=20-10", 1000), Err(()));
        assert_eq!(parse_range("bytes=-0", 1000), Err(()));
    }

    #[test]
    fn ignored() {
        assert_eq!(parse_range("items=0-1", 1000), Ok(None));
        assert_eq!(parse_range("bytes=abc", 1000), Ok(None));
    }

    #[test]
    fn len() {
        assert_eq!(ByteRange { start: 10, end: 19 }.len(), 10);
    }
}
