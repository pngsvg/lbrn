use super::DxfError;

const BINARY_DXF_SENTINEL: &[u8] = b"AutoCAD Binary DXF";
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// Windows-1252 decoding table for byte range `0x80..=0x9F`.
/// Bytes `0x00..=0x7F` and `0xA0..=0xFF` map directly via `char::from(b)`.
const WINDOWS_1252_C1: [char; 32] = [
    '\u{20AC}', '\u{FFFD}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{FFFD}', '\u{017D}', '\u{FFFD}',
    '\u{FFFD}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{FFFD}', '\u{017E}', '\u{0178}',
];

/// A single streamed `(group_code, raw_value)` pair from an ASCII DXF byte stream.
#[derive(Debug, Clone, Copy)]
pub(crate) struct GroupPair<'a> {
    pub code: i32,
    pub value: &'a [u8],
    pub code_line: usize,
}

impl<'a> GroupPair<'a> {
    /// Parses the group value as a finite `f64`, rejecting `NaN` and `Inf`.
    pub(crate) fn as_f64(&self) -> Result<f64, DxfError> {
        let trimmed = trim_ascii_bytes(self.value);
        let s = std::str::from_utf8(trimmed).map_err(|_| DxfError::InvalidNumber {
            line: self.code_line.saturating_add(1),
            code: self.code,
            raw: decode_win1252(trimmed),
        })?;
        let val = s.parse::<f64>().map_err(|_| DxfError::InvalidNumber {
            line: self.code_line.saturating_add(1),
            code: self.code,
            raw: s.to_string(),
        })?;
        if !val.is_finite() {
            return Err(DxfError::InvalidNumber {
                line: self.code_line.saturating_add(1),
                code: self.code,
                raw: s.to_string(),
            });
        }
        Ok(val)
    }

    /// Parses the group value as a base-10 `i32`.
    pub(crate) fn as_i32(&self) -> Result<i32, DxfError> {
        let trimmed = trim_ascii_bytes(self.value);
        let s = std::str::from_utf8(trimmed).map_err(|_| DxfError::InvalidNumber {
            line: self.code_line.saturating_add(1),
            code: self.code,
            raw: decode_win1252(trimmed),
        })?;
        s.parse::<i32>().map_err(|_| DxfError::InvalidNumber {
            line: self.code_line.saturating_add(1),
            code: self.code,
            raw: s.to_string(),
        })
    }

    /// Decodes a trimmed DXF string value as UTF-8 when valid, falling back to Windows-1252
    /// for pre-R2007 legacy codepage bytes and setting `*legacy_codepage_used = true`.
    pub(crate) fn decode_trimmed_string(&self, legacy_codepage_used: &mut bool) -> String {
        let trimmed = trim_ascii_bytes(self.value);
        match std::str::from_utf8(trimmed) {
            Ok(s) => s.to_string(),
            Err(_) => {
                *legacy_codepage_used = true;
                decode_win1252(trimmed)
            }
        }
    }

    /// Compares trimmed value bytes against an uppercase ASCII tag without allocating.
    pub(crate) fn value_eq_ignore_ascii_case(&self, expected: &str) -> bool {
        trim_ascii_bytes(self.value).eq_ignore_ascii_case(expected.as_bytes())
    }
}

/// Zero-copy streaming ASCII DXF lexer supporting `\r\n`, `\n`, and `\r` line endings while
/// enforcing a hard `max_lines` admission cap.
pub(crate) struct DxfLexer<'a> {
    bytes: &'a [u8],
    pos: usize,
    line_num: usize,
    max_lines: usize,
    peeked: Option<GroupPair<'a>>,
}

impl<'a> DxfLexer<'a> {
    /// Creates a new streaming lexer after rejecting Binary DXF signatures and stripping any
    /// leading UTF-8 BOM.
    pub(crate) fn new(input: &'a [u8], max_lines: usize) -> Result<Self, DxfError> {
        if input.starts_with(BINARY_DXF_SENTINEL) {
            return Err(DxfError::UnsupportedBinaryDxf);
        }
        let bytes = input.strip_prefix(UTF8_BOM).unwrap_or(input);
        Ok(Self {
            bytes,
            pos: 0,
            line_num: 0,
            max_lines,
            peeked: None,
        })
    }

    /// Peeks the next `(code, value)` pair without consuming it.
    pub(crate) fn peek_pair(&mut self) -> Result<Option<GroupPair<'a>>, DxfError> {
        if self.peeked.is_none() {
            self.peeked = self.read_pair_raw()?;
        }
        Ok(self.peeked)
    }

    /// Reads and consumes the next `(code, value)` pair.
    pub(crate) fn next_pair(&mut self) -> Result<Option<GroupPair<'a>>, DxfError> {
        if let Some(pair) = self.peeked.take() {
            return Ok(Some(pair));
        }
        self.read_pair_raw()
    }

    fn read_pair_raw(&mut self) -> Result<Option<GroupPair<'a>>, DxfError> {
        let Some((code_line, code_bytes)) = self.next_line()? else {
            return Ok(None);
        };

        let trimmed_code = trim_ascii_bytes(code_bytes);
        if trimmed_code.is_empty() && self.pos >= self.bytes.len() {
            return Ok(None);
        }

        let code_str = std::str::from_utf8(trimmed_code).map_err(|_| DxfError::InvalidGroupCode {
            line: code_line,
            raw: decode_win1252(trimmed_code),
        })?;
        let code = code_str
            .parse::<i32>()
            .map_err(|_| DxfError::InvalidGroupCode {
                line: code_line,
                raw: code_str.to_string(),
            })?;

        let Some((_val_line, value_bytes)) = self.next_line()? else {
            return Err(DxfError::UnexpectedEof(format!(
                "missing value line for group code {code} at line {code_line}"
            )));
        };

        Ok(Some(GroupPair {
            code,
            value: value_bytes,
            code_line,
        }))
    }

    /// Reads one raw line slice (without trailing `\r` or `\n`) and increments the 1-based line
    /// counter, enforcing `max_lines`.
    fn next_line(&mut self) -> Result<Option<(usize, &'a [u8])>, DxfError> {
        if self.pos >= self.bytes.len() {
            return Ok(None);
        }

        self.line_num = self.line_num.saturating_add(1);
        if self.line_num > self.max_lines {
            return Err(DxfError::LimitExceeded(format!(
                "DXF line count exceeded max_lines {}",
                self.max_lines
            )));
        }

        let start = self.pos;
        let rest = &self.bytes[start..];

        let mut end = rest.len();
        let mut advance = rest.len();
        for (idx, &b) in rest.iter().enumerate() {
            if b == b'\n' {
                end = idx;
                advance = idx + 1;
                break;
            }
            if b == b'\r' {
                end = idx;
                advance = if rest.get(idx + 1).copied() == Some(b'\n') {
                    idx + 2
                } else {
                    idx + 1
                };
                break;
            }
        }

        self.pos = start + advance;
        Ok(Some((self.line_num, &rest[..end])))
    }
}

fn trim_ascii_bytes(mut slice: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = slice.split_first() {
        if first.is_ascii_whitespace() {
            slice = rest;
        } else {
            break;
        }
    }
    while let Some((&last, rest)) = slice.split_last() {
        if last.is_ascii_whitespace() {
            slice = rest;
        } else {
            break;
        }
    }
    slice
}

fn decode_win1252(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        let ch = if (0x80..=0x9F).contains(&b) {
            WINDOWS_1252_C1[usize::from(b - 0x80)]
        } else {
            char::from(b)
        };
        out.push(ch);
    }
    out
}
