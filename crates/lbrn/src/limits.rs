use crate::error::{LbrnError, LimitKind};

/// Stage-0 admission and runtime safety caps for parsing untrusted `.lbrn` / `.lbrn2` files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParseLimits {
    pub max_total_bytes: usize,
    pub max_non_bitmap_xml_bytes: usize,
    pub max_single_bitmap_bytes: usize,
    pub max_total_bitmap_bytes: usize,
    pub max_xml_depth: usize,
    pub max_group_depth: usize,
    pub max_xml_nodes: usize,
    pub max_attrs_per_element: usize,
    pub max_verts_per_list: usize,
    pub max_instantiated_verts: usize,
    pub max_instantiated_prims: usize,
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self {
            max_total_bytes: 64 * 1024 * 1024,
            max_non_bitmap_xml_bytes: 32 * 1024 * 1024,
            max_single_bitmap_bytes: 24 * 1024 * 1024,
            max_total_bitmap_bytes: 48 * 1024 * 1024,
            max_xml_depth: 64,
            max_group_depth: 32,
            max_xml_nodes: 500_000,
            max_attrs_per_element: 128,
            max_verts_per_list: 200_000,
            max_instantiated_verts: 2_000_000,
            max_instantiated_prims: 2_000_000,
        }
    }
}

/// Output of the Stage-0 raw-byte admission pre-scanner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrescanResult<'a> {
    /// Valid UTF-8 XML slice with any leading UTF-8 BOM stripped.
    pub xml: &'a str,
    /// Total raw input byte length (including optional BOM).
    pub total_bytes: usize,
    /// Estimated non-bitmap XML bytes (excluding Base64 bitmap payloads).
    pub non_bitmap_xml_bytes: usize,
    /// Aggregate byte length of Base64 bitmap payloads detected during pre-scan.
    pub total_bitmap_bytes: usize,
}

/// Runs Stage-0 raw byte admission checks BEFORE `roxmltree::Document::parse`.
///
/// Enforces:
/// - `max_total_bytes`
/// - Valid UTF-8 (stripping an optional leading UTF-8 BOM)
/// - `max_single_bitmap_bytes`, `max_total_bitmap_bytes`, and `max_non_bitmap_xml_bytes`
///   by measuring Base64 payloads inside `Data="..."` attributes on `<Shape ... Type="Bitmap" ...>`
///   and inside `<Data>...</Data>` child elements without decoding Base64 bytes.
pub fn prescan_raw_bytes<'a>(
    input: &'a [u8],
    limits: &ParseLimits,
) -> Result<PrescanResult<'a>, LbrnError> {
    if input.len() > limits.max_total_bytes {
        return Err(LbrnError::LimitExceeded {
            kind: LimitKind::TotalBytes,
            limit: limits.max_total_bytes,
        });
    }

    let utf8 = std::str::from_utf8(input).map_err(|err| LbrnError::InvalidUtf8 {
        detail: err.to_string(),
    })?;
    let xml = utf8.strip_prefix('\u{FEFF}').unwrap_or(utf8);
    let bytes = xml.as_bytes();

    let mut total_bitmap_bytes: usize = 0;
    let mut i: usize = 0;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }

        // Skip XML comments <!-- ... -->
        if bytes[i..].starts_with(b"<!--") {
            if let Some(end_rel) = find_subslice(&bytes[i + 4..], b"-->") {
                i = i + 4 + end_rel + 3;
                continue;
            }
            break;
        }

        // Skip CDATA <![CDATA[ ... ]]>
        if bytes[i..].starts_with(b"<![CDATA[") {
            if let Some(end_rel) = find_subslice(&bytes[i + 9..], b"]]>") {
                i = i + 9 + end_rel + 3;
                continue;
            }
            break;
        }

        // Skip processing instructions <? ... ?>
        if bytes[i..].starts_with(b"<?") {
            if let Some(end_rel) = find_subslice(&bytes[i + 2..], b"?>") {
                i = i + 2 + end_rel + 2;
                continue;
            }
            break;
        }

        // Skip closing tags and declarations
        if i + 1 >= bytes.len() || bytes[i + 1] == b'/' || bytes[i + 1] == b'!' {
            i += 1;
            continue;
        }

        // Read opening tag name
        let name_start = i + 1;
        let mut pos = name_start;
        while pos < bytes.len() && is_tag_name_byte(bytes[pos]) {
            pos += 1;
        }
        let tag_name = &bytes[name_start..pos];

        if tag_name == b"Shape" {
            let (tag_end, is_bitmap, data_attr_len) = scan_shape_open_tag(bytes, pos);
            if let (true, Some(payload_len)) = (is_bitmap, data_attr_len) {
                charge_bitmap_payload(payload_len, &mut total_bitmap_bytes, limits)?;
            }
            i = tag_end;
            continue;
        }

        if tag_name == b"Data" {
            let (tag_end, self_closing) = scan_open_tag_end(bytes, pos);
            i = tag_end;
            if !self_closing {
                let Some(close_rel) = find_subslice(&bytes[i..], b"</Data>") else {
                    continue;
                };
                charge_bitmap_payload(close_rel, &mut total_bitmap_bytes, limits)?;
                i += close_rel + b"</Data>".len();
            }
            continue;
        }

        let (tag_end, _) = scan_open_tag_end(bytes, pos);
        i = tag_end;
    }

    let non_bitmap_xml_bytes = xml.len().saturating_sub(total_bitmap_bytes);
    if non_bitmap_xml_bytes > limits.max_non_bitmap_xml_bytes {
        return Err(LbrnError::LimitExceeded {
            kind: LimitKind::NonBitmapXmlBytes,
            limit: limits.max_non_bitmap_xml_bytes,
        });
    }

    Ok(PrescanResult {
        xml,
        total_bytes: input.len(),
        non_bitmap_xml_bytes,
        total_bitmap_bytes,
    })
}

fn charge_bitmap_payload(
    payload_len: usize,
    total_bitmap_bytes: &mut usize,
    limits: &ParseLimits,
) -> Result<(), LbrnError> {
    if payload_len > limits.max_single_bitmap_bytes {
        return Err(LbrnError::LimitExceeded {
            kind: LimitKind::SingleBitmapBytes,
            limit: limits.max_single_bitmap_bytes,
        });
    }
    let next_total = total_bitmap_bytes.saturating_add(payload_len);
    if next_total > limits.max_total_bitmap_bytes {
        return Err(LbrnError::LimitExceeded {
            kind: LimitKind::TotalBitmapBytes,
            limit: limits.max_total_bitmap_bytes,
        });
    }
    *total_bitmap_bytes = next_total;
    Ok(())
}

fn is_tag_name_byte(b: u8) -> bool {
    !b.is_ascii_whitespace() && b != b'>' && b != b'/' && b != b'<' && b != b'='
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn scan_open_tag_end(bytes: &[u8], mut pos: usize) -> (usize, bool) {
    let mut quote: Option<u8> = None;
    while pos < bytes.len() {
        let b = bytes[pos];
        match quote {
            Some(q) => {
                if b == q {
                    quote = None;
                }
            }
            None => {
                if b == b'"' || b == b'\'' {
                    quote = Some(b);
                } else if b == b'>' {
                    let self_closing = pos > 0 && bytes[pos - 1] == b'/';
                    return (pos + 1, self_closing);
                }
            }
        }
        pos += 1;
    }
    (bytes.len(), false)
}

fn scan_shape_open_tag(bytes: &[u8], mut pos: usize) -> (usize, bool, Option<usize>) {
    let mut is_bitmap = false;
    let mut data_attr_len: Option<usize> = None;

    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            return (bytes.len(), is_bitmap, data_attr_len);
        }
        if bytes[pos] == b'>' {
            return (pos + 1, is_bitmap, data_attr_len);
        }
        if bytes[pos] == b'/' {
            if pos + 1 < bytes.len() && bytes[pos + 1] == b'>' {
                return (pos + 2, is_bitmap, data_attr_len);
            }
            pos += 1;
            continue;
        }

        let attr_start = pos;
        while pos < bytes.len() && is_tag_name_byte(bytes[pos]) {
            pos += 1;
        }
        let attr_name = &bytes[attr_start..pos];

        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'=' {
            continue;
        }
        pos += 1;

        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || (bytes[pos] != b'"' && bytes[pos] != b'\'') {
            continue;
        }

        let quote = bytes[pos];
        pos += 1;
        let val_start = pos;
        while pos < bytes.len() && bytes[pos] != quote {
            pos += 1;
        }
        let val_slice = &bytes[val_start..pos];
        if pos < bytes.len() {
            pos += 1;
        }

        if attr_name == b"Type" && val_slice == b"Bitmap" {
            is_bitmap = true;
        } else if attr_name == b"Data" {
            data_attr_len = Some(val_slice.len());
        }
    }

    (bytes.len(), is_bitmap, data_attr_len)
}
