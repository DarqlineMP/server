//! The RenderWare binary stream that DFF and TXD files are written in: chunks of a 12-byte header (id, size, library
//! stamp) and a body that is often a list of chunks itself.

pub(super) struct Chunk<'a> {
    pub id: u32,
    /// The library stamp of the writer, which tells the stream's version (`version_of`).
    pub stamp: u32,
    pub body: &'a [u8],
}

/// The chunks that make up `bytes`, end to end. Bytes after the last whole chunk are ignored, as the game ignores them.
pub(super) fn chunks(bytes: &[u8]) -> Result<Vec<Chunk<'_>>, String> {
    let out = file_chunks(bytes);
    let at: usize = out.iter().map(|c| 12 + c.body.len()).sum();
    if at + 12 <= bytes.len() {
        let id = u32::from_le_bytes(bytes[at..at + 4].try_into().expect("4 bytes"));
        return Err(format!("chunk 0x{id:X} runs past the end of the file"));
    }
    Ok(out)
}

/// The whole chunks a file starts with, up to the first that runs past its end: the game reads a file only up to the
/// chunk it looks for, so whatever an editor left after the model is never read.
pub(super) fn file_chunks(bytes: &[u8]) -> Vec<Chunk<'_>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 12 <= bytes.len() {
        let word = |k: usize| u32::from_le_bytes(bytes[at + k..at + k + 4].try_into().expect("4 bytes"));
        let (id, size, stamp) = (word(0), word(4) as usize, word(8));
        let Some(body) = bytes.get(at + 12..).and_then(|rest| rest.get(..size)) else {
            break;
        };
        out.push(Chunk { id, stamp, body });
        at += 12 + size;
    }
    out
}

/// The chunks of a list that starts `rest`, read one after another up to its first chunk `last`, whatever the size of
/// the list's own chunk says: the game reads a stream so, and some editors grow a list without its size.
pub(super) fn chunks_until(rest: &[u8], last: u32) -> Result<Vec<Chunk<'_>>, String> {
    let mut out: Vec<Chunk<'_>> = Vec::new();
    let mut at = 0;
    while out.last().is_none_or(|c| c.id != last) {
        let header = rest
            .get(at..at + 12)
            .ok_or_else(|| format!("the file ends before chunk 0x{last:X}"))?;
        let word = |k: usize| u32::from_le_bytes(header[k..k + 4].try_into().expect("4 bytes"));
        let (id, size, stamp) = (word(0), word(4) as usize, word(8));
        let body = rest
            .get(at + 12..)
            .and_then(|r| r.get(..size))
            .ok_or_else(|| format!("chunk 0x{id:X} runs past the end of the file"))?;
        out.push(Chunk { id, stamp, body });
        at += 12 + size;
    }
    Ok(out)
}

/// The first chunk `id` of `list`; `what` names the list in the error.
pub(super) fn find<'a, 'b>(list: &'b [Chunk<'a>], id: u32, what: &str) -> Result<&'b Chunk<'a>, String> {
    list.iter()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("a {what} of the file has no chunk 0x{id:X}"))
}

/// The RenderWare version a library stamp stands for, as 0x3XYZZ (3.6.0.3 is 0x36003).
pub(super) fn version_of(stamp: u32) -> u32 {
    if stamp & 0xFFFF_0000 != 0 {
        // The stamp keeps the version past 3.0 in ten bits from bit 22 and the build in six bits from bit 16.
        ((3 << 16) + (((stamp >> 22) & 1023) << 8)) | ((stamp >> 16) & 63)
    } else {
        stamp << 8
    }
}

/// A string chunk's text: up to its first NUL.
pub(super) fn read_string(body: &[u8]) -> String {
    let end = body.iter().position(|&b| b == 0).unwrap_or(body.len());
    String::from_utf8_lossy(&body[..end]).into_owned()
}

/// Little-endian fields read in order from a chunk body.
pub(super) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, at: 0 }
    }

    pub(super) fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let out = self
            .at
            .checked_add(n)
            .and_then(|end| self.bytes.get(self.at..end))
            .ok_or_else(|| "a chunk of the file is cut short".to_owned())?;
        self.at += n;
        Ok(out)
    }

    pub(super) fn skip(&mut self, n: usize) -> Result<(), String> {
        self.bytes(n).map(|_| ())
    }

    pub(super) fn u8(&mut self) -> Result<u8, String> {
        Ok(self.bytes(1)?[0])
    }

    pub(super) fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().expect("2 bytes")))
    }

    pub(super) fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().expect("4 bytes")))
    }

    pub(super) fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }

    pub(super) fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32()?))
    }

    pub(super) fn vec3(&mut self) -> Result<[f32; 3], String> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
}
