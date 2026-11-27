//! Resource packets: client files and views (docs/protocol/resources.md).

use super::*;

const PKT_RESOURCE_FILES: u8 = 0x96;

const PKT_RESOURCE_REMOVE: u8 = 0x97;

const PKT_VIEW_OPEN: u8 = 0x98;

const PKT_VIEW_CLOSE: u8 = 0x99;

const PKT_VIEW_DATA: u8 = 0x9A;

const PKT_VIEW_STATUS: u8 = 0x9B;

const PKT_VIEW_ACTION: u8 = 0x9C;

/// Bytes of a resource name with a client part, NUL-padded.
pub const RESOURCE_NAME_LEN: usize = 32;

/// Bytes of a client file path inside its resource, NUL-padded.
pub const CLIENT_PATH_LEN: usize = 96;

/// A client file's SHA-256.
pub const CLIENT_FILE_HASH_LEN: usize = 32;

pub const MAX_CLIENT_FILES: usize = 64;

pub const MAX_CLIENT_FILE_SIZE: u32 = 4 * 1024 * 1024;

pub const MAX_CLIENT_RESOURCE_SIZE: u64 = 16 * 1024 * 1024;

/// One manifest entry: path, size, hash.
pub const CLIENT_FILE_ENTRY_LEN: usize = CLIENT_PATH_LEN + 4 + CLIENT_FILE_HASH_LEN;

pub const RESOURCE_FILES_PER_PACKET: usize = 7;

pub const RESOURCE_FILES_BODY_LEN: usize = RESOURCE_FILES_PER_PACKET * CLIENT_FILE_ENTRY_LEN;

pub const VIEW_INPUT_NONE: u8 = 0;

pub const VIEW_INPUT_FULL: u8 = 1;

pub const VIEW_INPUT_REGIONS: u8 = 2;

/// Bytes of a snapshot topic or an action name, NUL-padded: `[a-z0-9_]`, 1..31.
pub const VIEW_NAME_LEN: usize = 32;

/// JSON bytes of one `ViewData` part; a snapshot takes up to `MAX_VIEW_DATA_PARTS` of them.
pub const VIEW_DATA_LEN: usize = 1024;

pub const MAX_VIEW_DATA_PARTS: usize = 16;

pub const VIEW_FIELDS_LEN: usize = 1024;

pub const MAX_VIEW_FIELDS: usize = 16;

pub const MAX_VIEW_FIELD_NAME_LEN: usize = 31;

pub const MAX_VIEW_TEXT_LEN: usize = 255;

/// `ViewOpen.origins`: the auth sites a view of a connection in PreAuth may `fetch`, newline-separated, NUL-padded; empty
/// for any other view. Each passes `web_origin_str_ok`.
pub const VIEW_ORIGINS_LEN: usize = 256;

pub const MAX_VIEW_ORIGINS: usize = 4;

/// Bytes of one origin.
pub const MAX_WEB_ORIGIN_LEN: usize = 63;

/// The tag of an action field's value.
pub const VIEW_FIELD_BOOLEAN: u8 = 0;

pub const VIEW_FIELD_NUMBER: u8 = 1;

pub const VIEW_FIELD_STRING: u8 = 2;

/// The value of one `ViewAction` field, as its tag says. A number is finite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewFieldValue<'a> {
    Boolean(bool),
    Number(f64),
    String(&'a str),
}

/// The `count` fields of a `ViewAction` as (name, value), in the order they came, then only padding. None for more than
/// `MAX_VIEW_FIELDS`, a name of the wrong length or outside `[a-z0-9_]`, an unknown tag, a boolean other than 0 or 1, a
/// non-finite number, a string that is not UTF-8, a field past the buffer or a non-zero byte after the last field. Which
/// fields an action takes and their limits are its schema's.
pub fn read_view_fields(bytes: &[u8], count: u8) -> Option<Vec<(&str, ViewFieldValue<'_>)>> {
    if usize::from(count) > MAX_VIEW_FIELDS {
        return None;
    }
    let mut r = Reader::new(bytes);
    let mut out = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let name_len = usize::from(r.u8()?);
        if !(1..=MAX_VIEW_FIELD_NAME_LEN).contains(&name_len) {
            return None;
        }
        let name = r.take(name_len)?;
        if !name
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return None;
        }
        let name = std::str::from_utf8(name).ok()?;
        let value = match r.u8()? {
            VIEW_FIELD_BOOLEAN => ViewFieldValue::Boolean(match r.u8()? {
                0 => false,
                1 => true,
                _ => return None,
            }),
            VIEW_FIELD_NUMBER => {
                ViewFieldValue::Number(Some(f64::from_le_bytes(r.array()?)).filter(|v| v.is_finite())?)
            }
            VIEW_FIELD_STRING => {
                let len = usize::from(r.u8()?);
                ViewFieldValue::String(std::str::from_utf8(r.take(len)?).ok()?)
            }
            _ => return None,
        };
        out.push((name, value));
    }
    r.rest().iter().all(|&b| b == 0).then_some(out)
}

/// Appends one `ViewAction` field as `read_view_fields` reads it (tests write actions with it).
#[cfg(test)]
pub fn put_view_field(out: &mut Vec<u8>, name: &str, value: ViewFieldValue) {
    let mut w = Writer(std::mem::take(out));
    w.u8(name.len() as u8);
    w.bytes(name.as_bytes());
    match value {
        ViewFieldValue::Boolean(b) => {
            w.u8(VIEW_FIELD_BOOLEAN);
            w.u8(u8::from(b));
        }
        ViewFieldValue::Number(v) => {
            w.u8(VIEW_FIELD_NUMBER);
            w.put(v);
        }
        ViewFieldValue::String(s) => {
            w.u8(VIEW_FIELD_STRING);
            w.u8(s.len() as u8);
            w.bytes(s.as_bytes());
        }
    }
    *out = w.finish();
}

pub const VIEW_STATUS_READY: u8 = 0;

pub const VIEW_STATUS_DOWNLOAD: u8 = 1;

pub const VIEW_STATUS_INTEGRITY: u8 = 2;

pub const VIEW_STATUS_UNAVAILABLE: u8 = 3;

pub const VIEW_STATUS_PAGE: u8 = 4;

/// `[a-z0-9_-]`, 1..31 bytes.
pub fn resource_name_str_ok(name: &str) -> bool {
    (1..RESOURCE_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

pub fn resource_name_ok(field: &[u8; RESOURCE_NAME_LEN]) -> bool {
    padded_text(field).is_some_and(resource_name_str_ok)
}

/// The MIME type served for a client file, by extension; `None` for a type a resource may not ship.
pub fn client_file_mime(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1;
    Some(match ext {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => return None,
    })
}

/// A relative path of `[a-z0-9_.-]` segments joined by `/`, 1..95 bytes, no empty, `.` or `..` segment, with an allowed
/// extension.
pub fn client_path_str_ok(path: &str) -> bool {
    (1..CLIENT_PATH_LEN).contains(&path.len())
        && path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
        })
        && client_file_mime(path).is_some()
}

pub fn client_path_ok(field: &[u8]) -> bool {
    padded_text(field).is_some_and(client_path_str_ok)
}

/// `[a-z0-9_]`, 1..31 bytes: a snapshot topic, an action or a field name.
pub fn view_name_str_ok(name: &str) -> bool {
    (1..VIEW_NAME_LEN).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// An auth site's origin, scheme and host and port only: `https://<host>[:port]` with a lowercase DNS name under a
/// top-level domain (no IP literal, single-label or `.localhost` host: nothing that names the player's own network), or
/// `http://127.0.0.1[:port]` / `http://localhost[:port]` for one on the player's own computer. At most 63 bytes.
pub fn web_origin_str_ok(origin: &str) -> bool {
    if origin.len() > MAX_WEB_ORIGIN_LEN {
        return false;
    }
    let (host_port, loopback_only) = if let Some(rest) = origin.strip_prefix("https://") {
        (rest, false)
    } else if let Some(rest) = origin.strip_prefix("http://") {
        (rest, true)
    } else {
        return false;
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (host_port, None),
    };
    // A default port written out is refused: the browser names such an origin without it.
    let default_port = if loopback_only { "80" } else { "443" };
    let port_ok = port.is_none_or(|p| {
        !p.is_empty()
            && p.len() <= 5
            && p != default_port
            && p.bytes().all(|b| b.is_ascii_digit())
            && p.parse::<u16>().is_ok_and(|n| n > 0)
    });
    let host_ok = if loopback_only {
        host == "127.0.0.1" || host == "localhost"
    } else {
        let tld = host.rsplit('.').next().unwrap_or_default();
        host.contains('.')
            && !tld.bytes().all(|b| b.is_ascii_digit())
            && tld != "localhost"
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= 63
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
    };
    port_ok && host_ok
}

/// The origins of a `ViewOpen`, in order; None when the field breaks its rules.
pub fn view_origins(field: &[u8; VIEW_ORIGINS_LEN]) -> Option<Vec<&str>> {
    if field.iter().all(|&b| b == 0) {
        return Some(Vec::new());
    }
    let text = padded_text(field)?;
    let origins: Vec<&str> = text.split('\n').collect();
    (origins.len() <= MAX_VIEW_ORIGINS && origins.iter().all(|o| web_origin_str_ok(o))).then_some(origins)
}

pub fn view_name_ok(field: &[u8; VIEW_NAME_LEN]) -> bool {
    padded_text(field).is_some_and(view_name_str_ok)
}

/// One manifest entry: path, size, SHA-256.
pub fn put_client_file_entry(out: &mut Vec<u8>, path: &str, size: u32, sha256: &[u8; CLIENT_FILE_HASH_LEN]) {
    // Appends to the caller's buffer in place.
    let mut w = Writer(std::mem::take(out));
    let mut field = [0u8; CLIENT_PATH_LEN];
    field[..path.len()].copy_from_slice(path.as_bytes());
    w.bytes(&field);
    w.put(size);
    w.bytes(sha256);
    *out = w.finish();
}

fn resource_files_ok(total: u8, first: u8, count: u8, entries: &[u8; RESOURCE_FILES_BODY_LEN]) -> bool {
    let (total, first, count) = (usize::from(total), usize::from(first), usize::from(count));
    if !(1..=MAX_CLIENT_FILES).contains(&total)
        || !(1..=RESOURCE_FILES_PER_PACKET).contains(&count)
        || first + count > total
    {
        return false;
    }
    let used = count * CLIENT_FILE_ENTRY_LEN;
    entries[..used].as_chunks::<CLIENT_FILE_ENTRY_LEN>().0.iter().all(|e| {
        let size = u32::from_le_bytes(e[CLIENT_PATH_LEN..CLIENT_PATH_LEN + 4].try_into().unwrap_or_default());
        client_path_ok(&e[..CLIENT_PATH_LEN]) && size <= MAX_CLIENT_FILE_SIZE
    }) && entries[used..].iter().all(|&b| b == 0)
}

impl Inbound {
    pub(super) fn decode_resources(id: u8, payload: &[u8]) -> Option<Inbound> {
        match id {
            PKT_VIEW_STATUS => {
                let mut r = Reader::new(payload);
                let packet = Inbound::ViewStatus {
                    event_id: r.u32()?,
                    view_id: r.u32()?,
                    status: r.u8()?,
                };
                r.finish(packet)
            }
            PKT_VIEW_ACTION => {
                let mut r = Reader::new(payload);
                let packet = Inbound::ViewAction {
                    event_id: r.u32()?,
                    view_id: r.u32()?,
                    revision: r.u32()?,
                    action: r.array()?,
                    count: r.u8()?,
                    fields: r.array()?,
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
    pub(super) fn encode_resources(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Inbound::ViewStatus {
                event_id,
                view_id,
                status,
            } => {
                let mut b = Writer::new(PKT_VIEW_STATUS);
                b.put(event_id);
                b.put(view_id);
                b.u8(status);
                b.finish()
            }
            Inbound::ViewAction {
                event_id,
                view_id,
                revision,
                action,
                count,
                fields,
            } => {
                let mut b = Writer::new(PKT_VIEW_ACTION);
                b.put(event_id);
                b.put(view_id);
                b.put(revision);
                b.bytes(&action);
                b.u8(count);
                b.bytes(&fields);
                b.finish()
            }
            _ => return None,
        })
    }
}

impl Outbound {
    pub(super) fn encode_resources(&self) -> Option<Vec<u8>> {
        Some(match *self {
            Outbound::ResourceFiles {
                event_id,
                name,
                generation,
                total,
                first,
                count,
                ref entries,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_FILES);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.bytes(&[total, first, count]);
                b.bytes(&entries[..]);
                b.finish()
            }
            Outbound::ResourceRemove {
                event_id,
                name,
                generation,
            } => {
                let mut b = Writer::new(PKT_RESOURCE_REMOVE);
                b.put(event_id);
                b.bytes(&name);
                b.put(generation);
                b.finish()
            }
            Outbound::ViewOpen {
                event_id,
                view_id,
                name,
                generation,
                entry,
                input,
                ref origins,
            } => {
                let mut b = Writer::new(PKT_VIEW_OPEN);
                b.put(event_id);
                b.put(view_id);
                b.bytes(&name);
                b.put(generation);
                b.bytes(&entry);
                b.u8(input);
                b.bytes(&origins[..]);
                b.finish()
            }
            Outbound::ViewClose { event_id, view_id } => {
                let mut b = Writer::new(PKT_VIEW_CLOSE);
                b.put(event_id);
                b.put(view_id);
                b.finish()
            }
            Outbound::ViewData {
                event_id,
                view_id,
                revision,
                topic,
                part,
                parts,
                len,
                ref data,
            } => {
                let mut b = Writer::new(PKT_VIEW_DATA);
                b.put(event_id);
                b.put(view_id);
                b.put(revision);
                b.bytes(&topic);
                b.bytes(&[part, parts]);
                b.put(len);
                b.bytes(&data[..]);
                b.finish()
            }
            _ => return None,
        })
    }
    pub(super) fn decode_resources(id: u8, payload: &[u8]) -> Option<Outbound> {
        match id {
            PKT_RESOURCE_FILES => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                let (total, first, count) = (r.u8()?, r.u8()?, r.u8()?);
                let entries: [u8; RESOURCE_FILES_BODY_LEN] = r.array()?;
                if !resource_name_ok(&name) || !resource_files_ok(total, first, count, &entries) {
                    return None;
                }
                let packet = Outbound::ResourceFiles {
                    event_id,
                    name,
                    generation,
                    total,
                    first,
                    count,
                    entries: Box::new(entries),
                };
                r.finish(packet)
            }
            PKT_RESOURCE_REMOVE => {
                let mut r = Reader::new(payload);
                let event_id = r.u32()?;
                let name = r.array()?;
                let generation = r.u32()?;
                if !resource_name_ok(&name) {
                    return None;
                }
                let packet = Outbound::ResourceRemove {
                    event_id,
                    name,
                    generation,
                };
                r.finish(packet)
            }
            PKT_VIEW_OPEN => {
                let mut r = Reader::new(payload);
                let (event_id, view_id) = (r.u32()?, r.u32()?);
                let name = r.array()?;
                let generation = r.u32()?;
                let entry: [u8; CLIENT_PATH_LEN] = r.array()?;
                let input = r.u8()?;
                let origins: [u8; VIEW_ORIGINS_LEN] = r.array()?;
                if !resource_name_ok(&name)
                    || !client_path_ok(&entry)
                    || input > VIEW_INPUT_REGIONS
                    || view_origins(&origins).is_none()
                {
                    return None;
                }
                let packet = Outbound::ViewOpen {
                    event_id,
                    view_id,
                    name,
                    generation,
                    entry,
                    input,
                    origins: Box::new(origins),
                };
                r.finish(packet)
            }
            PKT_VIEW_CLOSE => {
                let mut r = Reader::new(payload);
                let packet = Outbound::ViewClose {
                    event_id: r.u32()?,
                    view_id: r.u32()?,
                };
                r.finish(packet)
            }
            PKT_VIEW_DATA => {
                let mut r = Reader::new(payload);
                let (event_id, view_id, revision) = (r.u32()?, r.u32()?, r.u32()?);
                let topic = r.array()?;
                let (part, parts) = (r.u8()?, r.u8()?);
                let len = r.u16()?;
                let data: [u8; VIEW_DATA_LEN] = r.array()?;
                if !view_name_ok(&topic)
                    || parts == 0
                    || usize::from(parts) > MAX_VIEW_DATA_PARTS
                    || part >= parts
                    || usize::from(len) > VIEW_DATA_LEN
                    || data[usize::from(len)..].iter().any(|&b| b != 0)
                {
                    return None;
                }
                let packet = Outbound::ViewData {
                    event_id,
                    view_id,
                    revision,
                    topic,
                    part,
                    parts,
                    len,
                    data: Box::new(data),
                };
                r.finish(packet)
            }
            _ => None,
        }
    }
}
