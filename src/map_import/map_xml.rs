//! XML `.map` files: `object` and `removeWorldObject` elements, read by a small scanner of tags and attributes; text,
//! comments and declarations are skipped.

use super::{Entry, Report, SourceObject, SourceRemoval, integer, label, number};

/// A start or empty-element tag.
struct Tag<'a> {
    line: usize,
    name: &'a str,
    attrs: Vec<(&'a str, String)>,
}

impl Tag<'_> {
    fn get(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| *k == key).map(|(_, v)| v.as_str())
    }

    fn number(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(number)
    }

    fn integer(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(integer)
    }

    fn flag(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    fn place(&self, keys: [&str; 3]) -> Option<[f64; 3]> {
        Some([self.number(keys[0])?, self.number(keys[1])?, self.number(keys[2])?])
    }
}

pub(super) fn parse(text: &str, report: &mut Report) -> Result<Vec<Entry>, String> {
    let mut entries = Vec::new();
    for tag in tags(text)? {
        match tag.name {
            "map" => {}
            "object" => {
                if let Some(object) = object(&tag, report) {
                    entries.push(Entry::Object(object));
                }
            }
            "removeWorldObject" => {
                if let Some(removal) = removal(&tag, report) {
                    entries.push(Entry::Removal(removal));
                }
            }
            "vehicle" => report.skip("vehicles are not imported", tag.line),
            "pickup" | "racepickup" => report.skip("pickups are not imported", tag.line),
            other => report.skip(format!("<{other}> elements are not imported"), tag.line),
        }
    }
    Ok(entries)
}

/// The interior attribute: absent is 0, -1 is every interior (None).
fn interior(tag: &Tag) -> Result<Option<i64>, ()> {
    match tag.get("interior") {
        None => Ok(Some(0)),
        Some(_) => match tag.integer("interior").ok_or(())? {
            -1 => Ok(None),
            i => Ok(Some(i)),
        },
    }
}

fn object(tag: &Tag, report: &mut Report) -> Option<SourceObject> {
    let line = tag.line;
    let (Some(model), Some(pos)) = (tag.integer("model"), tag.place(["posX", "posY", "posZ"])) else {
        report.skip("the model or position is missing or not a number", line);
        return None;
    };
    // A missing rotation is zero.
    let rot = ["rotX", "rotY", "rotZ"].map(|k| tag.number(k).unwrap_or(0.0));
    let Ok(interior) = interior(tag) else {
        report.skip("the interior is not a whole number", line);
        return None;
    };
    let dimension = tag.integer("dimension");
    if dimension.is_some_and(|d| d != 0 && d != -1) {
        report.change(
            "the virtual world is not kept: dlmp.load_map places the whole map in one",
            line,
        );
    }
    // `scaleX`, `scaleY` and `scaleZ` override `scale` axis by axis.
    let base = tag.number("scale").unwrap_or(1.0);
    let axes = ["scaleX", "scaleY", "scaleZ"].map(|k| tag.number(k).unwrap_or(base));
    let uniform = axes.iter().all(|a| *a == axes[0]);
    if !uniform {
        report.change("a scale that differs by axis is not kept", line);
    }
    if tag.integer("alpha").is_some_and(|a| a != 255) {
        report.change("transparency is not kept", line);
    }
    if tag.flag("collisions") == Some(false) {
        report.change("collision is not turned off", line);
    }
    if tag.flag("doublesided") == Some(true) {
        report.change("double-sided faces are not kept", line);
    }
    Some(SourceObject {
        line,
        model,
        pos,
        rot,
        interior,
        every_world: dimension == Some(-1),
        stream_distance: None,
        scale: if uniform { axes[0] } else { 1.0 },
        name: tag.get("id").and_then(label),
    })
}

fn removal(tag: &Tag, report: &mut Report) -> Option<SourceRemoval> {
    let line = tag.line;
    let (Some(model), Some(pos), Some(radius)) = (
        tag.integer("model"),
        tag.place(["posX", "posY", "posZ"]),
        tag.number("radius"),
    ) else {
        report.skip("the model, position or radius is missing or not a number", line);
        return None;
    };
    let Ok(interior) = interior(tag) else {
        report.skip("the interior is not a whole number", line);
        return None;
    };
    // `lodModel` names the SA Classic LOD of the model; SA DE has no LOD models, so removing the model is enough.
    Some(SourceRemoval {
        line,
        model: (model != -1).then_some(model),
        pos,
        radius,
        interior,
        every_world: true,
    })
}

/// The start and empty-element tags of the document in order.
fn tags(text: &str) -> Result<Vec<Tag<'_>>, String> {
    let mut out = Vec::new();
    let mut rest = text;
    let mut line = 1;
    while let Some(at) = rest.find('<') {
        line += rest[..at].matches('\n').count();
        rest = &rest[at..];
        let skip_to = |end: &str| -> Result<usize, String> {
            rest.find(end)
                .map(|at| at + end.len())
                .ok_or_else(|| format!("line {line}: the markup is not closed"))
        };
        let len = if rest.starts_with("<!--") {
            skip_to("-->")?
        } else if rest.starts_with("<?") {
            skip_to("?>")?
        } else if rest.starts_with("<!") || rest.starts_with("</") {
            skip_to(">")?
        } else {
            let (tag, len) = tag(&rest[1..], line)?;
            out.push(tag);
            1 + len
        };
        line += rest[..len].matches('\n').count();
        rest = &rest[len..];
    }
    Ok(out)
}

/// A tag after its `<`, and the length up to and including its `>`.
fn tag(text: &str, line: usize) -> Result<(Tag<'_>, usize), String> {
    let broken = || format!("line {line}: a broken tag");
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ':' | '.');
    let name_len = text.find(|c: char| !is_name(c)).ok_or_else(broken)?;
    if name_len == 0 {
        return Err(broken());
    }
    let mut tag = Tag {
        line,
        name: &text[..name_len],
        attrs: Vec::new(),
    };
    let mut at = name_len;
    loop {
        let rest = &text[at..];
        let trimmed = rest.trim_start();
        at += rest.len() - trimmed.len();
        if trimmed.starts_with("/>") {
            return Ok((tag, at + 2));
        }
        if trimmed.starts_with('>') {
            return Ok((tag, at + 1));
        }
        let key_len = trimmed.find(|c: char| !is_name(c)).ok_or_else(broken)?;
        if key_len == 0 {
            return Err(broken());
        }
        let key = &trimmed[..key_len];
        let after = trimmed[key_len..].trim_start();
        let after = after.strip_prefix('=').ok_or_else(broken)?.trim_start();
        let quote = after
            .chars()
            .next()
            .filter(|q| *q == '"' || *q == '\'')
            .ok_or_else(broken)?;
        let value_len = after[1..].find(quote).ok_or_else(broken)?;
        tag.attrs.push((key, unescape(&after[1..1 + value_len])));
        at = text.len() - after.len() + 1 + value_len + 1;
    }
}

fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}
