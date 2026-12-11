//! Animation blocks a resource ships (ADR 0088): IFP files of version ANP3 whose clips move the game's ped bones.

use crate::protocol::{MAX_ANIMATION_BLOCK_CLIPS, MAX_CLIENT_FILE_SIZE, game_anim_clip_str_ok};

/// The game's numbers of its ped bones, which name the bone of each sequence in an IFP file.
const PED_BONES: [i32; 32] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 21, 22, 23, 24, 25, 26, 31, 32, 33, 34, 35, 36, 41, 42, 43, 44, 51, 52, 53, 54, 201,
    301, 302,
];

/// Key frames one sequence holds at most: the game counts them in an `i16`.
const MAX_KEYS: i32 = 0x7FFF;

/// Bytes of a name in an IFP file, NUL-padded.
const NAME_LEN: usize = 24;

/// Bytes of a key frame of a compressed rotation (type 3), and of a rotation with the root's translation (type 4).
const ROTATION_KEY_LEN: usize = 10;
const ROOT_KEY_LEN: usize = 16;

/// An animation block a resource declares, checked: its file and its clips in the file's order.
#[derive(Debug)]
pub(crate) struct DeclaredBlock {
    pub name: String,
    pub bytes: Vec<u8>,
    pub clips: Vec<String>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize, what: &str) -> Result<&[u8], String> {
        let end = self.at.checked_add(n).filter(|&end| end <= self.bytes.len());
        let end = end.ok_or_else(|| format!("the file ends inside {what}"))?;
        let out = &self.bytes[self.at..end];
        self.at = end;
        Ok(out)
    }

    fn i32(&mut self, what: &str) -> Result<i32, String> {
        let b = self.take(4, what)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    // A NUL-terminated name of `NAME_LEN` bytes; None for one without its NUL or not ASCII.
    fn name(&mut self, what: &str) -> Result<Option<String>, String> {
        let field = self.take(NAME_LEN, what)?;
        let end = field.iter().position(|&b| b == 0);
        Ok(end
            .and_then(|end| std::str::from_utf8(&field[..end]).ok())
            .filter(|name| name.is_ascii())
            .map(str::to_string))
    }
}

/// Checks an animation block and gives its clip names in the order of the file, which is the order clients number them
/// in. The block name inside the file is not read: clients give the block a name of their own.
pub(crate) fn check_block(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() > MAX_CLIENT_FILE_SIZE as usize {
        return Err(format!("over {MAX_CLIENT_FILE_SIZE} bytes"));
    }
    if !bytes.starts_with(b"ANP3") {
        return Err("not an IFP file of version ANP3".into());
    }
    let mut r = Reader { bytes, at: 0 };
    r.take(4 + 4 + NAME_LEN, "the header")?;
    let count = r.i32("the header")?;
    if !(1..=MAX_ANIMATION_BLOCK_CLIPS as i32).contains(&count) {
        return Err(format!("{count} clips: a block holds 1..={MAX_ANIMATION_BLOCK_CLIPS}"));
    }
    let mut clips: Vec<String> = Vec::new();
    for index in 0..count {
        let what = format!("clip {index}");
        let name = r
            .name(&what)?
            .filter(|n| game_anim_clip_str_ok(n))
            .ok_or_else(|| format!("{what}: a clip name is 1..=23 printable ASCII characters without spaces"))?;
        if clips.iter().any(|c| c.eq_ignore_ascii_case(&name)) {
            return Err(format!("clip '{name}' is in the block twice"));
        }
        let sequences = r.i32(&what)?;
        let size = r.i32(&what)?;
        r.i32(&what)?;
        if !(1..=PED_BONES.len() as i32).contains(&sequences) {
            return Err(format!(
                "clip '{name}': {sequences} sequences, one for each of up to {} bones",
                PED_BONES.len()
            ));
        }
        let mut bones = Vec::with_capacity(sequences as usize);
        let mut key_bytes = 0usize;
        for s in 0..sequences {
            let what = format!("clip '{name}', sequence {s}");
            r.name(&what)?
                .filter(|n| !n.is_empty())
                .ok_or_else(|| format!("{what}: a sequence name is 1..=23 ASCII characters"))?;
            let kind = r.i32(&what)?;
            let keys = r.i32(&what)?;
            let bone = r.i32(&what)?;
            let key_len = match kind {
                3 => ROTATION_KEY_LEN,
                4 => ROOT_KEY_LEN,
                _ => return Err(format!("{what}: key frames of type {kind}, not compressed (3 or 4)")),
            };
            if !(1..=MAX_KEYS).contains(&keys) {
                return Err(format!("{what}: {keys} key frames, 1..={MAX_KEYS}"));
            }
            if !PED_BONES.contains(&bone) {
                return Err(format!("{what}: bone {bone} is not a ped bone of the game"));
            }
            if bones.contains(&bone) {
                return Err(format!("clip '{name}': bone {bone} has two sequences"));
            }
            bones.push(bone);
            let len = key_len * keys as usize;
            r.take(len, &what)?;
            key_bytes += len;
        }
        if usize::try_from(size).ok() != Some(key_bytes) {
            return Err(format!(
                "clip '{name}': its header gives {size} bytes of key frames, its sequences hold {key_bytes}"
            ));
        }
        clips.push(name);
    }
    Ok(clips)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn name(text: &str) -> Vec<u8> {
        let mut field = text.as_bytes().to_vec();
        field.resize(NAME_LEN, 0);
        field
    }

    // A clip of one sequence per bone in `bones`, `keys` key frames each, type 4 on bone 0 and type 3 elsewhere.
    pub(crate) fn clip(clip_name: &str, bones: &[i32], keys: i32) -> Vec<u8> {
        let mut body = Vec::new();
        let mut size = 0;
        for &bone in bones {
            let kind: i32 = if bone == 0 { 4 } else { 3 };
            let len = if bone == 0 { ROOT_KEY_LEN } else { ROTATION_KEY_LEN };
            body.extend(name("Bone"));
            body.extend(kind.to_le_bytes());
            body.extend(keys.to_le_bytes());
            body.extend(bone.to_le_bytes());
            body.extend(vec![0u8; len * keys as usize]);
            size += len as i32 * keys;
        }
        let mut out = name(clip_name);
        out.extend((bones.len() as i32).to_le_bytes());
        out.extend(size.to_le_bytes());
        out.extend(1i32.to_le_bytes());
        out.extend(body);
        out
    }

    pub(crate) fn block(clips: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"ANP3".to_vec();
        out.extend(0u32.to_le_bytes());
        out.extend(name("whatever"));
        out.extend((clips.len() as i32).to_le_bytes());
        for c in clips {
            out.extend(c);
        }
        out
    }

    #[test]
    fn a_block_gives_its_clips_in_order() {
        let file = block(&[clip("wave", &[0, 22, 23], 3), clip("ArmsUp", &[32], 1)]);
        assert_eq!(check_block(&file), Ok(vec!["wave".to_string(), "ArmsUp".to_string()]));
    }

    #[test]
    fn a_block_that_breaks_a_rule_is_refused() {
        let bad = [
            block(&[]),
            block(&[clip("wave", &[0], 1), clip("WAVE", &[0], 1)]),
            block(&[clip("two words", &[0], 1)]),
            block(&[clip("wave", &[0, 0], 1)]),
            block(&[clip("wave", &[9], 1)]),
            block(&[clip("wave", &[-1], 1)]),
            block(&[clip("wave", &[0], 0)]),
            block(&[clip("a_name_of_twenty_four_ch", &[0], 1)]),
        ];
        for file in bad {
            assert!(check_block(&file).is_err());
        }
        let file = block(&[clip("wave", &[0, 22], 2)]);
        assert!(check_block(&file[..file.len() - 1]).is_err(), "truncated");
        let mut wrong_size = file.clone();
        wrong_size[36 + 28] ^= 1;
        assert!(check_block(&wrong_size).is_err(), "a size the sequences do not hold");
        let mut kind = file.clone();
        kind[36 + 36 + 24] = 1;
        assert!(check_block(&kind).is_err(), "uncompressed key frames");
        assert!(check_block(b"ANPK").is_err());
    }
}
